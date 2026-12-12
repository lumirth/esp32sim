//! Clocked SPI3 DMA data phases. ESP-IDF v5.5.1 S3 gdma_reg.h,
//! spi_reg.h, system_reg.h. Timing and arbitration assumptions in EX276.
use super::*;
mod grants;
pub(crate) use grants::Arbiter;
use crate::rough_memory::{MemoryKind, memory_kind};
use esp_periph::gdma::DmaDesc;

struct Beat {
    due: u64,
    desc: DmaDesc,
    control: u32,
    address: u32,
    n: usize,
}

fn plan(b: &mut SocBus, ch: usize, tx: bool, descriptor: u32, pos: u32, conf: u32)
        -> Result<(Beat,MemoryKind),DmaDescriptorFault> {
    if descriptor & 3 != 0 || SramDma::offset(descriptor,12).is_err() {
        return Err(DmaDescriptorFault::Read { descriptor, word: DmaDescriptorWord::Control, fault: Fault::Prohibited });
    }
    let (control,d) = DescriptorWalk::new(1).read(b,descriptor)?;
    if conf & (1<<12) != 0 && !d.owner_dma { return Err(DmaDescriptorFault::NotOwned { descriptor }); }
    let len = if tx { d.length } else { d.size };
    let invalid = DmaDescriptorFault::BufferRead { descriptor, address: d.buf, fault: Fault::Prohibited };
    if len <= pos || len > d.size { return Err(invalid); }
    let address = d.buf.checked_add(pos).ok_or(invalid)?;
    let (kind,block) = if SramDma::offset(d.buf,len as usize).is_ok() {
        // TRM tables 3.4-2 to 3.4-4. Receive alignment applies
        // only to burst transfers. TX supports unaligned tails.
        if !tx && b.periph.gdma.inp[ch].conf0 & 8 != 0 && (d.buf | d.size) & 3 != 0 {
            return Err(invalid);
        }
        (MemoryKind::Internal,4)
    } else {
        let block = 16 << ((conf>>13) & 3);
        let span = (block - address % block).min(len-pos);
        if block > 64 || (!tx && (d.buf | len) & (block-1) != 0) ||
            !(DBUS_LOW..DBUS_HIGH).contains(&address) ||
            memory_kind(address,&b.mmu) != Some(MemoryKind::Psram) ||
            !b.lookup(address).is_some_and(|e| e.writable != 0 && e.hi-address >= span) {
            return Err(invalid);
        }
        (MemoryKind::Psram,span)
    };
    let count = (len-pos).min(block) as usize;
    Ok((Beat { due:0, desc:d, control, address, n:count },kind))
}

pub(in crate::bus) struct Stream {
    ch: usize,
    tx: bool,
    wanted: usize,
    clocks: u64,
    started: bool,
    shifted: usize,
    data: Vec<u8>,
    written: usize,
    beat: Option<Beat>,
}

impl Stream {
    pub(in crate::bus) fn deadline(&self) -> Option<u64> { self.beat.as_ref().map(|b| b.due) }

    fn occupancy(&self, b: &SocBus) -> usize {
        if self.tx { b.spi_tx_fifo[self.ch].bytes.len() } else { self.shifted - self.written }
    }

    fn observe(&self, b: &mut SocBus) {
        let n = self.occupancy(b);
        let stats = &mut b.service.as_mut().unwrap().stats;
        stats.occupancy = n;
        stats.high_water = stats.high_water.max(n);
    }

    // One outstanding grant. Descriptors are sampled at request and the
    // payload at completion. A cancelled grant still occupied the port.
    fn request(&mut self, b: &mut SocBus) -> Result<(),DmaDescriptorFault> {
        if self.beat.is_some() || b.periph.system.read(0x1c) & 64 == 0 { return Ok(()); }
        let n = self.occupancy(b);
        let (descriptor,pos,conf) = if self.tx {
            let c = b.periph.gdma.out[self.ch];
            if !c.running || b.spi_tx_fifo[self.ch].ends_at_eof || n == GDMA_TX_FIFO_CAPACITY ||
                self.shifted + n >= self.wanted && c.buf_pos == 0 { return Ok(()); }
            (c.desc,c.buf_pos,c.conf1)
        } else {
            if n == 0 { return Ok(()); }
            let c = b.periph.gdma.inp[self.ch];
            (c.desc,c.buf_pos,c.conf1)
        };
        let (mut beat,kind) = plan(b,self.ch,self.tx,descriptor,pos,conf)?;
        let count = beat.n;
        if self.tx {
            if count > GDMA_TX_FIFO_CAPACITY-n { return Ok(()); }
        } else if n < count && self.shifted < self.wanted { return Ok(()); }
        let count = if self.tx { count } else { count.min(n) };
        let now = b.digital_time();
        let due = b.service.as_mut().unwrap().dma(now,kind,count as u32);
        beat.due = due; beat.n = count;
        self.beat = Some(beat);
        Ok(())
    }

    fn commit(&mut self, b: &mut SocBus) -> Result<(),DmaDescriptorFault> {
        let Some(Beat { desc,control,address,n,.. }) = self.beat.take() else { return Ok(()) };
        let descriptor = desc.addr;
        if self.tx {
            let mut fifo = std::mem::take(&mut b.spi_tx_fifo[self.ch]);
            b.append_mapped_bytes(address,n,&mut fifo.bytes)
                .map_err(|(address,fault)| DmaDescriptorFault::BufferRead { descriptor,address,fault })?;
            b.service.as_mut().unwrap().stats.tx_read += n as u64;
            let mut c = b.periph.gdma.out[self.ch];
            c.buf_pos += n as u32;
            if c.buf_pos == desc.length {
                if c.conf0 & 4 != 0 {
                    b.write32_unpriced(descriptor,control & !(1<<31))
                        .map_err(|fault| DmaDescriptorFault::Writeback { descriptor,fault })?;
                }
                c.int_raw |= 1;
                if desc.eof {
                    c.eof_desc = descriptor;
                    fifo.ends_at_eof = true;
                    if c.conf0 & OUT_EOF_ON_POP == 0 { c.int_raw |= OUT_EOF; }
                    else { fifo.pop_interrupts |= OUT_EOF; }
                }
                c.desc = desc.next;
                c.buf_pos = 0;
                if desc.next == 0 {
                    c.running = false;
                    fifo.pop_interrupts |= OUT_TOTAL_EOF;
                }
                b.irq_dirty = true;
            }
            b.periph.gdma.out[self.ch] = c;
            b.spi_tx_fifo[self.ch] = fifo;
            if !self.started { self.started = true; b.spi3_remaining = self.clocks; }
        } else {
            // Never redirect an already reserved write through a modified link.
            let (word,d) = DescriptorWalk::new(1).read(b,descriptor)?;
            if (word,d.buf,d.next) != (control,desc.buf,desc.next) ||
                b.scatter_dma_in(self.ch,&self.data[self.written..self.written+n],Some(self.wanted as u32),false).is_err() {
                return Err(DmaDescriptorFault::Writeback { descriptor, fault: Fault::Prohibited });
            }
            self.written += n;
            b.service.as_mut().unwrap().stats.rx_written += n as u64;
            b.irq_dirty = true;
        }
        self.observe(b);
        Ok(())
    }

    fn edge(&mut self, b: &mut SocBus) -> bool {
        if self.tx {
            let f = &mut b.spi_tx_fifo[self.ch];
            if f.bytes.is_empty() {
                b.periph.gdma.out[self.ch].int_raw |= 1<<7;
                b.periph.spi3.int_raw |= 1<<18;
                return false;
            }
            self.data.push(f.bytes.remove(0));
            if f.bytes.is_empty() {
                b.periph.gdma.out[self.ch].int_raw |= f.pop_interrupts;
                b.irq_dirty |= f.pop_interrupts != 0;
                *f = SpiTxFifo::default();
            }
        } else if self.occupancy(b) == GDMA_TX_FIFO_CAPACITY {
            b.periph.gdma.inp[self.ch].int_raw |= 1<<8;
            b.periph.spi3.int_raw |= 1<<17;
            return false;
        }
        self.shifted += 1;
        b.service.as_mut().unwrap().stats.shifted += 1;
        self.observe(b);
        if self.shifted < self.wanted { b.spi3_remaining = self.clocks; }
        else if self.tx { b.periph.spi3.complete_dma_tx(&self.data); }
        else if let Some(t) = b.periph.spi3.take_transfer() {
            b.periph.spi3.finish_transfer(t,&self.data);
            b.periph.spi3.dma_rx = None;
            b.irq_dirty = true;
        }
        true
    }

    fn advance(&mut self, b: &mut SocBus) -> Result<bool,DmaDescriptorFault> {
        let edge = self.started && self.shifted < self.wanted && b.spi3_remaining == 0;
        let grant = self.deadline().is_some_and(|due| due <= b.digital_time());
        let wire_first = b.service.as_ref().unwrap().profile.wire_first;
        if grant && !wire_first { self.commit(b)?; }
        if edge && !self.edge(b) {
            b.service.as_mut().unwrap().stats.lost += 1;
            if self.tx { b.periph.gdma.out[self.ch].running = false; }
            else { b.periph.gdma.inp[self.ch].running = false; }
            b.abort_stream();
            return Ok(false);
        }
        if grant && wire_first { self.commit(b)?; }
        let completed = if self.tx { self.shifted } else { self.written };
        if completed == self.wanted {
            b.irq_dirty = true;
            return Ok(false);
        }
        Ok(true)
    }
}

impl SocBus {
    fn abort_stream(&mut self) {
        self.spi_stream = None;
        self.spi3_remaining = 0;
        self.spi3_fetch_left = 0;
        self.spi3_pins = None;
        self.periph.spi3.abort_transfer();
        self.irq_dirty = true;
        self.service.as_mut().unwrap().stats.occupancy = 0;
    }

    pub(in crate::bus) fn stream_control(&mut self, addr: u32, v: u32, start: bool) -> bool {
        let s = self.spi_stream.as_mut().unwrap();
        if addr == 0x600c001c && v & 64 == 0 { s.beat = None; }
        if addr == 0x600c0024 && v & 64 != 0 {
            self.abort_stream();
            return false;
        }
        if start {
            self.service.as_mut().unwrap().stats.unsupported = Some("wait for SPI3 receive DMA to drain before restarting");
            return true;
        }
        let base = 0x6003f000 + s.ch as u32 * crate::periph::GDMA_CH_STRIDE + if s.tx { 0x60 } else { 0 };
        if (addr == 0x600c0020 && v & (1<<16) != 0) ||
            (addr == base && v & 1 != 0) ||
            (addr == base+0x20 && v & (7 << if s.tx {20} else {21}) != 0) ||
            (addr == base+0x48 && v & 63 != 1) {
            let kept = if s.tx && addr != base && addr != base+0x48 { self.spi_tx_fifo[s.ch].bytes.len() } else { 0 };
            self.abort_stream();
            self.service.as_mut().unwrap().stats.occupancy = kept;
        }
        false
    }

    pub(in crate::bus) fn start_stream(&mut self) {
        let spi = &self.periph.spi3;
        let user = spi.read(0x10);
        let tx = spi.dma_tx_pending.is_some();
        let rx = user & (1<<28) != 0 && spi.read(0x30) & (1<<27) != 0;
        if !tx && !rx { return; }
        let bits = (spi.read(0x1c)&0x3ffff)+1;
        self.spi3_fetch_left = 0;
        if bits & 7 != 0 || user >> 27 != (if tx {1} else {2}) || self.spi3_fetch_cost != 0 {
            self.service.as_mut().unwrap().stats.unsupported = Some("use byte-aligned SPI3 DMA, one data phase only, without snapshot fetch delay");
            self.abort_stream();
            return;
        }
        let channel = if tx {
            self.periph.gdma.out.iter().zip(&self.spi_tx_fifo).position(|(c,f)| c.peri_sel == 1 && (c.running || !f.bytes.is_empty()))
        } else { self.periph.gdma.in_channel_for(1) };
        let Some(ch) = channel else {
            self.service.as_mut().unwrap().stats.unsupported = Some("arm a GDMA link on trigger 1 before SPI3 DMA");
            self.abort_stream();
            return;
        };
        if self.periph.gdma.inp[ch].conf0 & 16 != 0 {
            self.service.as_mut().unwrap().stats.unsupported = Some("disable MEM_TRANS_EN before using a channel for SPI3");
            self.abort_stream();
            return;
        }
        let wanted = (bits/8) as usize;
        let clocks = self.spi3_remaining / wanted as u64;
        let started = !tx || !self.spi_tx_fifo[ch].bytes.is_empty();
        self.spi3_remaining = if started { clocks } else { 0 };
        // Board API returns a complete reply. Acquire it once and clock the
        // bytes into the FIFO separately. No mid-transaction board feedback.
        let mut data = if tx { Vec::with_capacity(wanted) }
            else if let Some(pins) = self.spi3_pins.take() { self.board.spi_transfer_pins(3,pins,&[],wanted) }
            else { self.board.spi_transfer(3,&[],wanted) };
        if !tx { data.resize(wanted,0xff); }
        let s = Stream { ch,tx,wanted,clocks,started,shifted:0,data,written:0,beat:None };
        s.observe(self);
        self.spi_stream = Some(Box::new(s));
    }

    fn advance_stream(&mut self, request: bool) {
        let Some(mut s) = self.spi_stream.take() else { return };
        match if request { s.request(self).map(|_|true) } else { s.advance(self) } {
            Ok(true) => self.spi_stream = Some(s),
            Ok(false) => {}
            Err(fault) => {
                self.abort_stream();
                if s.tx { self.fail_spi2_dma(3,s.ch,fault); }
                else {
                    self.spi3_dma_fault = Some(fault);
                    let c = &mut self.periph.gdma.inp[s.ch];
                    if c.desc == 0 { c.int_raw |= 1<<4; }
                    c.fail_receive(&mut self.irq_dirty);
                }
            }
        }
    }

    // Approximate a single queue packed towards its consumer. L2's 7-bit
    // count saturates at 127, with a distinct FULL flag for byte 128.
    pub(in crate::bus) fn stream_status(&self, off: u32) -> Option<u32> {
        let stride = crate::periph::GDMA_CH_STRIDE;
        let ch = (off/stride) as usize;
        let (l1,l2,l3,shift) = match off%stride {
            0x78 if self.periph.gdma.out.get(ch)?.peri_sel == 1 => {
                let n = self.spi_tx_fifo[ch].bytes.len();
                (n.saturating_sub(144),n.saturating_sub(16).min(128),n.min(16),11)
            }
            0x18 if self.periph.gdma.inp.get(ch)?.peri_sel == 1 => {
                let n = self.spi_stream.as_ref().filter(|s| !s.tx && s.ch == ch).map_or(0,|s| s.occupancy(self));
                (n.min(24),n.saturating_sub(24).min(128),n.saturating_sub(152),12)
            }
            _ => return None,
        };
        let flags = |n: usize, max| u32::from(n == max) | u32::from(n == 0)<<1;
        Some(flags(l1,24) | flags(l2,128)<<2 | flags(l3,16)<<4 |
            (l1 as u32)<<6 | (l2.min(127) as u32)<<shift | (l3 as u32)<<(shift+7))
    }
}
