//! ESP32-S3 TRM §§3.4.3, 3.4.12. ESP-IDF 5.5.1 gdma_reg.h
//! IN_CONF0.MEM_TRANS_EN, IN_PRI.RX_PRI, OUT_PRI.TX_PRI.
//! One non-preemptible grant at a time. A memory copy stages one
//! source beat between the OUT and IN grants of the same channel.
use super::*;
use crate::periph::{GDMA_CHANNELS as N, GDMA_CH_STRIDE};

#[derive(Default)]
struct Stage {
    data: Vec<u8>,
    eof: bool,
}

struct CopyGrant { ch: usize, tx: bool, beat: Beat }

#[derive(Default)]
pub(crate) struct Arbiter {
    stage: [Stage;N],
    grant: Option<CopyGrant>,
    next: [usize;10],
}

impl Arbiter {
    pub(crate) fn deadline(&self) -> Option<u64> { self.grant.as_ref().map(|g| g.beat.due) }

    pub(crate) fn control(&mut self, addr: u32, v: u32) {
        if addr == 0x600c0024 && v & 64 != 0 { *self = Self::default(); }
        if addr == 0x600c001c && v & 64 == 0 { self.grant = None; }
        if addr >> 12 != 0x6003f { return; }
        let ch = ((addr & 4095)/GDMA_CH_STRIDE) as usize;
        if ch >= N { return; }
        let reset = match (addr & 4095)%GDMA_CH_STRIDE {
            0 => v & 17 != 16,
            0x60 => v & 1 != 0,
            0x20 => v & (7<<21) != 0,
            0x80 => v & (7<<20) != 0,
            _ => false,
        };
        if reset {
            self.stage[ch] = Stage::default();
            if self.grant.as_ref().is_some_and(|g| g.ch == ch) { self.grant = None; }
        }
    }
}

impl SocBus {
    pub(in crate::bus) fn service_dma(&mut self) {
        if self.spi_stream.is_some() { self.advance_stream(false); }
        let now = self.digital_time();
        let arb = &mut self.service.as_mut().unwrap().grants;
        if arb.deadline().is_some_and(|due| due <= now) {
            let g = arb.grant.take().unwrap();
            let (ch,tx) = (g.ch,g.tx);
            if self.copy_complete(g).is_err() { self.copy_fault(ch,tx); }
        }
        self.arbitrate();
    }

    fn copy_fault(&mut self, ch: usize, tx: bool) {
        if tx {
            self.periph.gdma.out[ch].running = false;
            self.periph.gdma.out[ch].int_raw |= 4;
        } else {
            let c = &mut self.periph.gdma.inp[ch];
            if c.desc == 0 { c.int_raw |= 16; }
            c.fail_receive(&mut self.irq_dirty);
        }
        self.service.as_mut().unwrap().grants.stage[ch] = Stage::default();
        self.irq_dirty = true;
    }

    pub(in crate::bus) fn arbitrate(&mut self) {
        let arb = &self.service.as_ref().unwrap().grants;
        if arb.grant.is_some() || self.spi_stream.as_ref().is_some_and(|s| s.beat.is_some()) ||
            self.periph.system.read(0x1c) & 64 == 0 { return; }
        if self.spi_stream.is_none() && !self.periph.gdma.inp.iter().any(|c| c.running && c.conf0 & 16 != 0) { return; }
        let mut requests = [None;N];
        for (ch,slot) in requests.iter_mut().enumerate() {
            let (r,o) = (&self.periph.gdma.inp[ch],&self.periph.gdma.out[ch]);
            let spi = self.spi_stream.as_ref().filter(|s| s.ch == ch);
            let tx = if let Some(s) = spi { s.tx }
                else if r.conf0 & 16 == 0 || !r.running { continue; }
                else if !arb.stage[ch].data.is_empty() { false }
                else if o.running { true }
                else { continue };
            let pri = ((if tx { o.pri } else { r.pri }) & 15).min(9) as usize;
            let rank = (ch+N-arb.next[pri])%N;
            *slot = Some((9-pri,rank,ch,tx,spi.is_some()));
        }
        // SPI can be waiting on FIFO space. Reconsider the other candidates
        // without rotating priority or burning a grant on an empty request.
        while let Some((priority,_,ch,tx,spi)) = requests.iter().flatten().copied().min() {
            requests[ch] = None;
            if spi {
                self.advance_stream(true);
                if self.spi_stream.as_ref().is_none_or(|s| s.beat.is_none()) { continue; }
            } else {
                let r = self.periph.gdma.inp[ch];
                let o = self.periph.gdma.out[ch];
                let (desc,pos,conf) = if tx { (o.desc,o.buf_pos,o.conf1) } else { (r.desc,r.buf_pos,r.conf1) };
                let Ok((mut beat,kind)) = plan(self,ch,tx,desc,pos,conf) else {
                    self.copy_fault(ch,tx);
                    continue;
                };
                let now = self.digital_time();
                let s = self.service.as_mut().unwrap();
                if !tx { beat.n = beat.n.min(s.grants.stage[ch].data.len()); }
                beat.due = s.dma(now,kind,beat.n as u32);
                s.grants.grant = Some(CopyGrant { ch,tx,beat });
            }
            self.service.as_mut().unwrap().grants.next[9-priority] = (ch+1)%N;
            break;
        }
    }

    fn copy_complete(&mut self, g: CopyGrant) -> Result<(),()> {
        let CopyGrant { ch,tx,beat:Beat { desc,control,n,address,.. } } = g;
        let mut stage = std::mem::take(&mut self.service.as_mut().unwrap().grants.stage[ch]);
        if tx {
            self.append_mapped_bytes(address,n,&mut stage.data).map_err(|_|())?;
            let mut o = self.periph.gdma.out[ch];
            o.buf_pos += n as u32;
            stage.eof = o.buf_pos == desc.length && desc.eof;
            if o.buf_pos == desc.length {
                if o.conf0 & 4 != 0 { self.write32_unpriced(desc.addr,control & !(1<<31)).map_err(|_|())?; }
                o.int_raw |= 1;
                if desc.eof { o.eof_desc = desc.addr; o.int_raw |= OUT_EOF; }
                o.desc = desc.next;
                o.buf_pos = 0;
                if desc.next == 0 { o.int_raw |= OUT_TOTAL_EOF; o.running = false; }
            }
            self.periph.gdma.out[ch] = o;
        } else {
            let (word,d) = DescriptorWalk::new(1).read(self,desc.addr).map_err(|_|())?;
            if (word,d.buf,d.next) != (control,desc.buf,desc.next) { return Err(()); }
            let eof = if stage.eof && stage.data.len() == n {
                self.periph.gdma.inp[ch].rx_eof_pos.checked_add(n as u32).ok_or(())?
            } else { u32::MAX };
            self.scatter_dma_in(ch,&stage.data[..n],Some(eof),false)?;
            stage.data.drain(..n);
            if !self.periph.gdma.inp[ch].running && (!stage.data.is_empty() || self.periph.gdma.out[ch].running) {
                self.periph.gdma.inp[ch].int_raw |= 16;
            }
        }
        self.irq_dirty = true;
        self.service.as_mut().unwrap().grants.stage[ch] = stage;
        Ok(())
    }
}
