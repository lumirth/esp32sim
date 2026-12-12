//! AW8737A v1.2 pp. 10,19–20. Use the upper latch/shutdown point (500 us).
//! PM1 v1.9 §9 specifies pulse count. Waveform uses an assumed 2 us half-period.
use super::{Board,CPU_HZ,SocBus};
const US:u64 = CPU_HZ/1_000_000;
const LATCH:u64 = 500*US;

#[derive(Default)]
pub struct Amp {
    high: bool,
    last: u64,
    rises: u8,
    remaining: u8,
    pub mode: u8,
}
impl Amp {
    pub(super) fn deadline(&self) -> Option<u64> {
        if self.remaining != 0 { Some(self.last+2*US) }
        else if self.rises != 0 && (self.mode==0 || !self.high) { Some(self.last+LATCH) }
        else { None }
    }
    fn edge(&mut self, now:u64, high:bool) {
        if self.high == high { return; }
        let width = now.saturating_sub(self.last);
        if high && self.mode==0 {
            if self.rises==0 || (width>US*3/4 && width<10*US) {
                self.rises = self.rises.saturating_add(1);
            }
        } else if !high && self.mode==0 && !(width>US*3/4 && width<10*US) {
            self.rises = 0;
        }
        self.last = now;
        self.high = high;
    }
    pub(super) fn advance(&mut self, now:u64) {
        while let Some(at) = self.deadline().filter(|&t| t<=now) {
            if self.remaining != 0 {
                self.remaining -= 1;
                self.edge(at,!self.high);
            } else if self.high && self.rises<=4 {
                self.mode = self.rises;
            } else {
                *self = Self::default();
            }
        }
    }
    pub(super) fn drive(&mut self, now:u64, high:bool, pulses:Option<u8>) {
        self.advance(now);
        if let Some(n) = pulses {
            if !self.high && high { self.remaining = n*2; }
        }
        self.edge(now,high);
    }
}
impl Board {
    /// Carrier arriving at the powered codec. ESP-IDF 5.5.1 S3 gpio_sig_map.h.
    /// This checks routing and dividers only. Mute and amplifier state are independent.
    pub fn codec_frame_hz(&self, bus: &SocBus) -> Option<u32> {
        if !self.rails.codec || !self.rails.l2 { return None; }
        let p = &bus.periph;
        let routes = esp_soc::pins::ChipPins::S3.routes(&p.gpio,&p.io_mux);
        for (tx,[mclk,bclk,ws,data]) in [(&p.i2s0,[23,22,24,25]),(&p.i2s1,[21,28,29,30])] {
            if tx.tx_running() && routes.matrix_output(18,mclk) && routes.matrix_output(17,bclk)
                && routes.matrix_output(15,ws) && routes.matrix_output(14,data) { return tx.derive_rate(); }
        }
        None
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::k150::machine;
    #[test]
    fn latch_then_ignore_short_pulses_until_shutdown() {
        let (_,shared) = machine(Default::default());
        let mut b = shared.borrow_mut();
        b.write_pm(0x10,4);
        b.write_pm(0x11,4);
        b.write_pm(0x13,0);
        for n in 0..=3 {
            let now = b.now;
            b.write_pm(0x53,0x80 | n<<5 | 3);
            b.advance(now+499*US);
            assert_eq!(b.amp.mode,0);
            b.advance(now+520*US);
            assert_eq!(b.amp.mode,n+1);
            b.write_pm(0x11,4);
            b.advance(now+522*US);
            b.write_pm(0x11,12);
            b.advance(now+1200*US);
            assert_eq!(b.amp.mode,n+1);
            b.write_pm(0x11,4);
            b.advance(now+1700*US);
            assert_eq!(b.amp.mode,0);
        }
    }
    #[test]
    fn codec_needs_rail_and_all_transmit_signals() {
        use emu_core::Bus as _;
        let (mut m,b) = machine(Default::default());
        for (pin,sig) in [(18,23),(17,22),(15,24),(14,25)] {
            m.bus.write32(0x60009004+4*pin,1<<12).unwrap();
            m.bus.write32(0x60004554+4*pin,sig).unwrap();
        }
        // 160 MHz / 25 / 4 / 32 bits per frame = 50 kHz.
        let i = &mut m.bus.periph.i2s0;
        i.write(0x34,2<<27 | 1<<26 | 25);
        i.write(0x2c,15<<18 | 3<<7);
        i.write(0x24,4);
        assert_eq!(b.borrow().codec_frame_hz(&m.bus),None);
        let mut board = b.borrow_mut();
        for reg in [0x10,0x11] { board.write_pm(reg,4); }
        board.write_pm(0x13,0);
        assert_eq!(board.codec_frame_hz(&m.bus),Some(50_000));
        drop(board);
        m.bus.write32(0x60004554+4*17,256).unwrap();
        assert_eq!(b.borrow().codec_frame_hz(&m.bus),None);
    }
}
