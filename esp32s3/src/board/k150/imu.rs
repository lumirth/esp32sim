//! Bosch BMI270 DS000-08 rev 1.6, sections 4.4, 5 and 6. Data path covers acceleration
//! in headerless FIFO mode. Other feature images are uncharacterized, not necessarily invalid.
use super::CPU_HZ;
use std::collections::VecDeque;
const IMAGE: &[u8;8192] = include_bytes!("bmi270.bin");
const US: u64 = CPU_HZ/1_000_000;
pub struct Bmi270 {
    pub reads: u64,
    pub drained: u64,
    pub violations: Vec<&'static str>,
    pub unknown_image: bool,
    pub unsupported_fifo: bool,
    pub ready_delay_us: u32,
    /// Environment supplies acceleration in g at each conversion time.
    pub acceleration: fn(u64)->[f64;3],
    regs: [u8;128],
    reset: u64, settle: u64, ready: Option<u64>,
    addr: usize, prepared: bool, upload: Option<Box<[u8;8192]>>,
    pulse_end: Option<u64>, next: u64, period: u64, fresh: bool,
    shadow: Option<([u8;6],u16)>, draining: bool,
    sample: [u8;6], fifo: VecDeque<u8>,
}
impl Default for Bmi270 {
    fn default() -> Self {
        let mut regs = [0;128];
        regs[0x7c] = 3;
        regs[0x40] = 0xa8;
        regs[0x41] = 2;
        regs[0x47] = 2;
        regs[0x48] = 2;
        regs[0x49] = 0x10;
        Self { regs, reads:0,drained:0,violations:Vec::new(), unknown_image:false,unsupported_fifo:false,
            acceleration: |_| [0.,0.,1.], reset:0,settle:0,ready:None,ready_delay_us:20_000,
            addr:0,prepared:false,upload:None,pulse_end:None,next:0,period:CPU_HZ/100,fresh:false,shadow:None,draining:false,sample:[0;6],fifo:VecDeque::new() }
    }
}
impl Bmi270 {
    pub(super) fn reset_at(&mut self, now: u64) {
        *self = Self { reset:now, acceleration:self.acceleration, ready_delay_us:self.ready_delay_us,
            violations:std::mem::take(&mut self.violations), ..Self::default() };
    }
    // §5.1 shadow group. Freeze data and length through the read transaction.
    pub(super) fn start(&mut self, read: bool, reg: u8) {
        self.draining = read && reg == 0x26;
        self.shadow = read.then_some((self.sample,self.fifo.len() as u16));
    }
    pub fn ready(&self, now: u64) -> bool { self.ready.is_some_and(|t| now>=t) }
    // §§4.7.5–6. In headerless acceleration mode 341 whole frames fit.
    // The full warning precedes the last two. Treat an empty FIFO as inactive.
    fn fifo_flags(&self) -> u8 {
        let bytes = self.fifo.len();
        let watermark = usize::from(self.regs[0x46]) + (usize::from(self.regs[0x47]&31)<<8);
        u8::from(bytes>=339*6) | u8::from(bytes!=0 && bytes>=watermark)<<1
    }
    // §§4.6.6, 4.9. INT1 has a board pull-up on L1.
    pub(super) fn int1_drive(&self) -> Option<bool> {
        let ctrl = self.regs[0x53];
        if ctrl&8==0 { return None; }
        let map = self.regs[0x58];
        let status = self.regs[0x1d];
        let (fifo,drdy) = if self.regs[0x55]&1!=0 { (status,status&128!=0) }
            else { (self.fifo_flags(),self.pulse_end.is_some()) };
        let high = (map&fifo&3!=0 || map&4!=0 && drdy)==(ctrl&2!=0);
        (!high || ctrl&4==0).then_some(high)
    }
    #[cfg(test)]
    pub(super) fn int1(&self) -> bool {
        self.int1_drive().unwrap_or(true)
    }
    pub(super) fn deadline(&self) -> Option<u64> {
        let next = self.ready.filter(|_| self.regs[0x7d]&4!=0 && self.period!=0).map(|r| r.max(self.next));
        next.into_iter().chain(self.pulse_end).min()
    }
    pub(super) fn advance(&mut self, now: u64) {
        if self.pulse_end.is_some_and(|end| end<=now) { self.pulse_end = None; }
        if self.regs[0x7d] & 4 == 0 || self.period == 0 || !self.ready(now) { return; }
        while self.next <= now {
            let scale = f64::from(16384 >> (self.regs[0x41]&3));
            for (out,x) in self.sample.as_chunks_mut::<2>().0.iter_mut().zip((self.acceleration)(self.next)) {
                out.copy_from_slice(&((x*scale) as i16).to_le_bytes());
            }
            self.fresh = true;
            self.regs[0x1d] |= 128;
            let end = self.next+CPU_HZ/6400;
            self.pulse_end = (end>now).then_some(end);
            if self.regs[0x49] & 0xf0 == 0x40 {
                if self.fifo.len()+6 <= 2048 {
                    self.fifo.extend(self.sample);
                } else if self.draining || !self.fifo.len().is_multiple_of(6) {
                    self.regs[2] |= 1<<6;
                } else if self.regs[0x48] & 1 == 0 {
                    self.fifo.drain(..6);
                    self.fifo.extend(self.sample);
                }
            }
            self.regs[0x1d] |= self.fifo_flags();
            self.next += self.period;
        }
    }
    pub(super) fn write(&mut self, reg: u8, v: u8, now: u64) {
        if reg >= 128 || now < self.reset + 450*US { return; }
        let prev = self.regs[reg as usize];
        self.regs[reg as usize] = v;
        match reg {
            0x1d => self.regs[0x1d] = prev,
            0x7e if v == 0xb6 => self.reset_at(now),
            0x7e if v == 0xb0 => self.fifo.clear(),
            0x7c if prev & 1 != 0 && v & 1 == 0 => self.settle = now + 450*US,
            0x59 if v == 0 => {
                if now < self.settle || self.regs[0x7c]&1 != 0 { self.violations.push("BMI270 upload before power save exit"); }
                if self.ready.is_some() { self.violations.push("BMI270 repeated initialization without reset"); }
                self.prepared = true;
                self.upload = Some(Box::new([0xff;8192]));
                self.addr = 0;
            }
            0x5b | 0x5c => self.addr = 2*(usize::from(self.regs[0x5b]&15) + 16*usize::from(self.regs[0x5c])),
            0x5e => {
                // DS000-08 §4.4 specifies an explicit zero even though §5.2.64
                // resets to zero. Retain unprepared bytes for identification only.
                if self.upload.is_none() {
                    self.violations.push("write INIT_CTRL=0 before BMI270 configuration data");
                    self.upload = Some(Box::new([0xff;8192]));
                }
                if let Some(byte) = self.upload.as_mut().and_then(|image| image.get_mut(self.addr)) { *byte = v; }
                else if self.addr <= 8192 { self.violations.push("BMI270 upload outside configuration memory"); }
                self.addr = self.addr.saturating_add(1);
            }
            0x59 if v == 1 => {
                self.unknown_image = self.upload.take().as_deref() != Some(IMAGE);
                self.ready = (self.prepared && !self.unknown_image).then(|| now + u64::from(self.ready_delay_us)*US);
                self.prepared = false;
                if self.regs[0x7d]&4!=0 { self.next = self.ready.unwrap_or(now)+self.period; }
            }
            0x46 | 0x47 => self.regs[0x1d] |= self.fifo_flags(),
            0x49 => {
                if (prev^v)&0x10!=0 || v&0x10==0 && (prev^v)&0xe0!=0 { self.fifo.clear(); }
                self.unsupported_fifo = v&0xe0 != 0 && v&0xf0 != 0x40;
            }
            0x40 => {
                self.period = match v&15 { rate @ 1..=12 => CPU_HZ / 1600 * (1 << (12-rate)), _ => 0 };
                self.next = self.ready.unwrap_or(now).max(now) + self.period;
            }
            0x7d if prev&4 == 0 && v&4 != 0 => self.next = self.ready.unwrap_or(now).max(now) + self.period,
            _ => {}
        }
    }
    pub(super) fn read(&mut self, reg: u8, now: u64) -> u8 {
        if now < self.reset + 450*US { return 0; }
        match reg {
            0 => 0x24,
            2 => std::mem::take(&mut self.regs[2]),
            3 => 0x10 | u8::from(self.fresh)<<7,
            0x0c..=0x11 => {
                if reg == 0x11 { self.reads += 1; }
                self.fresh = false;
                self.shadow.map_or(self.sample,|s| s.0)[usize::from(reg-12)]
            }
            0x18..=0x1a => ((now.saturating_sub(self.reset))/(CPU_HZ/25600)).to_le_bytes()[usize::from(reg-0x18)],
            0x1d => {
                let live = self.fifo_flags();
                std::mem::replace(&mut self.regs[0x1d],live)
            }
            0x21 => u8::from(self.ready(now)),
            0x24..=0x25 => self.shadow.map_or(self.fifo.len() as u16,|s| s.1).to_le_bytes()[usize::from(reg-0x24)],
            0x26 => {
                self.draining = true;
                if let Some(v) = self.fifo.pop_front() { self.drained += 1; v } else { 0x80 }
            }
            _ => self.regs.get(reg as usize).copied().unwrap_or(0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn upload(chunk: usize, wait: u64, corrupt: bool) -> Bmi270 {
        let mut b = Bmi270::default();
        assert_eq!(b.read(0,449*US),0);
        assert_eq!(b.read(0,450*US),0x24);
        b.write(0x7c,0,450*US);
        let wait = wait+450*US;
        b.write(0x59,0,wait);
        for (n,part) in IMAGE.chunks(chunk).enumerate() {
            let word = n*chunk/2;
            b.write(0x5b,(word&15) as u8,wait);
            b.write(0x5c,(word>>4) as u8,wait);
            for (i,&byte) in part.iter().enumerate() {
                b.write(0x5e,byte ^ u8::from(corrupt && n==0 && i==3),wait);
            }
        }
        b.write(0x59,1,wait);
        b
    }
    #[test]
    fn unprepared_image_can_be_identified_but_does_not_predict_readiness() {
        for corrupt in [false,true] {
            let mut b = Bmi270::default();
            b.write(0x7c,0,450*US);
            for (i,&byte) in IMAGE.iter().enumerate() {
                b.write(0x5e,byte ^ u8::from(corrupt && i==42),900*US);
            }
            b.write(0x59,1,900*US);
            assert_eq!(b.violations,["write INIT_CTRL=0 before BMI270 configuration data"]);
            assert_eq!(b.unknown_image,corrupt);
            assert!(!b.ready(CPU_HZ));
        }
    }
    #[test]
    fn word_addresses_chunking_and_ready_polling() {
        for chunk in [2,64,128,254,8192] {
            let mut b = upload(chunk,450*US,false);
            assert!(!b.unknown_image && b.violations.is_empty());
            for ms in 0..20 { assert_eq!(b.read(0x21,(900+ms*1000)*US),0); }
            assert_eq!(b.read(0x21,20900*US),1);
        }
        let mut early = upload(128,449*US,false);
        assert!(!early.violations.is_empty());
        assert_eq!(early.read(0x21,21_000*US),1,"undocumented consequence, report the violation separately");
        let damaged = upload(64,450*US,true);
        assert!(damaged.unknown_image && !damaged.ready(CPU_HZ));
    }
    #[test]
    fn avoid_torn_samples_and_protect_the_fifo_tail() {
        for stop in [false,true] {
            let mut b = upload(64,450*US,false);
            b.acceleration = |t| [if t<=CPU_HZ+CPU_HZ/25 { 1. } else { -1. },0.,0.];
            b.write(0x48,u8::from(stop),CPU_HZ);
            b.write(0x49,0x40,CPU_HZ);
            b.write(0x40,0xa6,CPU_HZ);
            b.write(0x7d,4,CPU_HZ);
            b.advance(CPU_HZ+CPU_HZ/25);
            b.start(true,12);
            assert_eq!(b.read(12,2*CPU_HZ),0);
            b.advance(2*CPU_HZ);
            assert_eq!(b.read(13,2*CPU_HZ),16);
            b.start(true,12);
            assert_eq!(b.read(13,2*CPU_HZ),240);
            b.advance(CPU_HZ+342*CPU_HZ/25);
            assert_eq!(b.fifo.len(),2046);
            assert_eq!(b.fifo[1],if stop { 16 } else { 240 });
            b.start(true,0x26);
            assert_eq!(b.read(0x26,15*CPU_HZ),0);
            b.advance(15*CPU_HZ);
            assert_eq!(b.fifo.len(),2045);
            assert_eq!(b.read(2,15*CPU_HZ),64);
            assert_eq!(b.read(2,15*CPU_HZ),0);
        }
    }
    #[test]
    fn odr_fifo_and_sensor_clock_are_independent_of_reads() {
        let mut b = upload(64,450*US,false);
        b.write(0x40,0xa7,CPU_HZ);
        b.write(0x49,0x40,CPU_HZ);
        b.write(0x7d,4,CPU_HZ);
        b.advance(2*CPU_HZ);
        assert_eq!(b.fifo.len(),300);
        assert_eq!(b.read(0x19,2*CPU_HZ),200);
        let wrap = (1<<24)*(CPU_HZ/25600);
        assert_eq!(b.read(0x1a,wrap-1),255);
        assert_eq!(b.read(0x1a,wrap),0);
        b.write(0x7e,0xb6,wrap);
        assert!(!b.ready(wrap) && b.fifo.is_empty());
    }
}
