//! M5PM1 v1.9, HW5/SW6. Table 3, §§IV–VI. See docs/k150-inputs.md for
//! the version caveat on one-shot timers and the POWERON example.
use super::CPU_HZ;

pub struct Pm1 {
    pub vbus: bool,
    pub battery_mv: u16,
    pub grove_in: bool,
    pub resets: u64,
    pub(super) regs: [u8;256],
    pub(super) deadline: Option<u64>,
    pub(super) boot_low_until: Option<u64>,
    restart: Option<(u64,u8,bool)>,
    timer: Option<u64>,
    now: u64,
    sources: u8,
    pub(super) powered: bool,
    low: bool,
    pins: u8,
    key: bool,
    event: bool,
    pressed: Option<u64>,
    click: Option<u64>,
    long: Option<u64>,
    last_address: u64,
    retry_until: Option<u64>,
}
impl Pm1 {
    pub fn new(vbus: bool, battery_mv: u16) -> Self {
        let mut pm = Self::initial(vbus,battery_mv);
        pm.sources = pm.connected();
        pm.supplies();
        pm
    }
    fn initial(vbus: bool, battery_mv: u16) -> Self {
        let mut regs = [0;256];
        for (i,v) in [(0,0x50),(1,0x20),(2,5),(3,6),(6,0x17),(8,0x40),(0x13,31),(0x34,244),(0x35,1),(0x49,0x2a)] { regs[i] = v; }
        Self { regs,vbus,battery_mv,grove_in:false,resets:0,deadline:None,
            boot_low_until:None,restart:None,timer:None,now:0,sources:0,powered:true,low:false,pins:17,
            key:false,event:false,pressed:None,click:None,long:None,last_address:0,retry_until:None }
    }
    pub fn l2(&self) -> bool { self.powered && self.regs[6]&2 != 0 }
    // §§IV.1, IV.3, V.1. Track physical insertions separately from PWR_SRC.
    // Connected 5 V rails are ideal. Boost feeds the ADC, never its own input.
    fn connected(&self) -> u8 {
        u8::from(self.battery_mv>=2400)<<2 | u8::from(self.grove_in)<<1 | u8::from(self.vbus)
    }
    fn source_bits(&self) -> u8 { self.connected() & if self.regs[6]&8==0 { 7 } else { 5 } }
    pub(super) fn out_mv(&self) -> u16 {
        if self.grove_in || self.regs[6]&8!=0 && (self.vbus || self.battery_mv!=0) { 5000 } else { 0 }
    }
    fn supplies(&mut self) {
        let sources = self.connected();
        let added = sources & !self.sources;
        let removed = self.sources & !sources;
        self.sources = sources;
        if sources&3==0 && self.battery_mv==0 {
            if self.powered {
                let mut dead = Self::initial(false,0);
                dead.grove_in = self.grove_in;
                dead.sources = 0;
                dead.regs[6] = 0;
                dead.powered = false;
                dead.resets = self.resets;
                dead.now = self.now;
                *self = dead;
            }
            return;
        }
        let cold = !self.powered;
        self.powered = true;
        if cold { self.regs[6] = 0x17; }
        let threshold = 200_000 + 781*u32::from(self.regs[8]);
        let mv100 = 100*u32::from(self.battery_mv);
        let low = sources&3==0 && if self.low { mv100 <= threshold+10_000 } else { mv100 < threshold };
        if low && !self.low { self.shutdown(false); }
        let recovered = self.low && !low;
        self.low = low;
        let valid = 1 | if self.regs[6]&8==0 { 2 } else { 0 } | if self.regs[6]&1==0 { 4 } else { 0 };
        for pin in 0..3 {
            let bit = 1<<pin;
            if valid&bit==0 { continue; }
            if added&bit!=0 { self.regs[0x41] |= 1<<(2*pin); }
            if removed&bit!=0 { self.regs[0x41] |= 2<<(2*pin); }
        }
        let added = added&valid;
        if added&3!=0 || recovered {
            self.wake((added&1)<<1 | (added&2)<<5);
            self.last_address = self.now;
        }
    }
    /// Button edges at the current board time. Zero-width inputs exercise only the status latch.
    pub fn power_key(&mut self, down: bool) {
        if self.key==down || !self.powered { return; }
        self.key = down;
        let cfg = self.regs[0x49];
        if down {
            self.event = true;
            self.last_address = self.now;
            if !self.l2() { self.wake(4); return; }
            self.pressed = Some(self.now);
            self.long = (cfg&128==0).then(|| self.now + CPU_HZ*(1+u64::from(cfg>>3&3)));
        } else {
            self.long = None;
            if let Some(start) = self.pressed.take() {
                let width = self.now-start;
                if width==0 || width > ((CPU_HZ/8) << (cfg>>1&3)) { return; }
                if self.click.take().is_some() {
                    if self.regs[0x4a]&1==0 { self.shutdown(false); } else { self.regs[0x42] |= 4; }
                } else { self.click = Some(self.now + ((CPU_HZ/8) << (cfg>>5&3))); }
            }
        }
        self.refresh_irq();
    }
    pub(super) fn sampled(&self, pin: u8) -> bool { self.pins&(1<<pin)!=0 }
    fn mux(&self, pin: u8) -> u8 { self.regs[0x16+usize::from(pin/4)] >> ((pin%4)*2) & 3 }
    fn refresh_irq(&mut self) {
        if !(0..5).any(|i| self.mux(i)==1) { self.regs[0x40..0x43].fill(0); }
        else if self.regs[5]!=0 { self.regs[0x42] |= 2; }
    }
    fn irq(&self) -> bool { (0x40..=0x42).any(|i| self.regs[i] & !self.regs[i+3] != 0) }
    /// High drive, excluding passive pulls.
    pub fn output(&self, pin: u8) -> bool { self.drive(pin)==Some(true) }
    pub(super) fn drive(&self, pin: u8) -> Option<bool> {
        if pin>4 || !self.powered { return None; }
        let high = match self.mux(pin) {
            0 if self.regs[0x10] & (1<<pin)!=0 => self.regs[0x11] & (1<<pin)!=0,
            1 => !self.irq(),
            _ => return None,
        };
        (!high || self.regs[0x13] & (1<<pin)==0).then_some(high)
    }
    pub(super) fn level(&self, pin: u8) -> Option<bool> {
        self.drive(pin).or_else(|| match self.regs[0x14+usize::from(pin/4)] >> ((pin%4)*2) & 3 {
            1 => Some(true), 2 => Some(false), _ => None,
        })
    }
    pub(super) fn sample(&mut self, values: u8) {
        let mut inputs = !self.regs[0x10]&31;
        for i in 0..5 { if self.mux(i)!=0 { inputs &= !(1<<i); } }
        let changed = (self.pins^values)&inputs;
        self.pins = values;
        self.regs[0x40] |= changed;
        self.refresh_irq();
        let wake = self.regs[0x18] & changed & !(values^self.regs[0x19]);
        if wake!=0 { self.wake(32); }
    }
    fn shutdown(&mut self, reset: bool) {
        if reset { self.regs[7] = 0; }
        let hold = self.regs[7];
        let keep = 1 | ((hold&0x60)>>3);
        self.regs[6] &= keep;
        for i in 0..5 {
            if hold&(1<<i)!=0 { continue; }
            self.regs[0x10] &= !(1<<i);
            self.regs[0x11] &= !(1<<i);
            self.regs[0x13] |= 1<<i;
            for reg in [0x14,0x16] { self.regs[reg+i/4] &= !(3<<(2*(i%4))); }
        }
        self.regs[10] = 0;
        self.deadline = None;
        if reset || self.regs[0x3c]&7!=3 { self.cancel_timer(); }
        self.click = None;
        self.long = None;
        self.pressed = None;
        self.boot_low_until = None;
        self.restart = None;
        self.refresh_irq();
    }
    fn reset(&mut self, reason: u8, download: bool) {
        self.shutdown(true);
        self.resets += 1;
        self.restart = Some((self.now+CPU_HZ/2,reason,download));
    }
    fn wake(&mut self, source: u8) {
        if self.l2() || self.low || !self.powered || self.restart.is_some() { return; }
        self.regs[6] |= 0x12;
        if self.regs[7]&32==0 { self.regs[6] |= 4; }
        self.regs[5] |= source;
        self.cancel_timer();
        self.last_address = self.now;
        self.refresh_irq();
    }
    fn cancel_timer(&mut self) { self.timer = None; self.regs[0x3c] = 0; }
    pub(super) fn next(&self) -> Option<u64> {
        [self.deadline,self.timer,self.restart.map(|r| r.0),self.click,self.long,self.boot_low_until].into_iter().flatten().min()
    }
    pub(super) fn advance(&mut self, now: u64) {
        self.now = now;
        self.supplies();
        if self.boot_low_until.is_some_and(|d| now>=d) { self.boot_low_until = None; }
        if let Some((_,reason,download)) = self.restart.filter(|r| now>=r.0) {
            self.restart = None;
            self.wake(reason);
            if download { self.boot_low_until = Some(now+CPU_HZ/2); }
        }
        if self.deadline.is_some_and(|d| now>=d) { self.reset(0,false); }
        if self.long.is_some_and(|d| now>=d) { self.reset(0,true); }
        if self.click.is_some_and(|d| now>=d) {
            self.click = None;
            if self.regs[0x49]&1==0 { self.reset(8,false); } else { self.regs[0x42] |= 1; }
        }
        if self.timer.is_some_and(|d| now>=d) {
            let action = self.regs[0x3c]&7;
            self.cancel_timer();
            match action {
                1 => self.regs[5] |= 1,
                2 => self.reset(1,false),
                3 => self.wake(1),
                4 => self.shutdown(false),
                _ => {}
            }
        }
        self.refresh_irq();
    }
    pub(super) fn address(&mut self, now: u64) -> bool {
        let timeout = u64::from(self.regs[9]&15)*CPU_HZ;
        let idle = self.boot_low_until.is_none() && (self.regs[0x31]|self.regs[0x33])&16==0;
        if idle && timeout!=0 && now.saturating_sub(self.last_address)>=timeout && self.retry_until.is_none_or(|d| now>=d) {
            self.retry_until = Some(now+CPU_HZ*3/10);
            return false;
        }
        self.retry_until = None;
        self.last_address = now;
        true
    }
    pub(super) fn write(&mut self, reg: u8, v: u8, now: u64) {
        self.now = now;
        let i = usize::from(reg);
        match reg {
            5 | 0x40..=0x42 => self.regs[i] &= v,
            6 => self.regs[6] = v&31,
            7 => self.regs[7] = v&127,
            10 | 11 if reg==10 || v==0xa5 => {
                if reg==10 { self.regs[10] = v; }
                let count = self.regs[10];
                self.deadline = (count!=0).then(|| now+u64::from(count)*CPU_HZ);
            }
            12 => match v {
                0xa1 => self.shutdown(false),
                0xa2 | 0xa3 => self.reset(16,v==0xa3),
                _ => {}
            }
            0x18 => {
                let mut enabled = v & 0x1d;
                for pair in [5,24] { if enabled&pair==pair { enabled &= !pair; } }
                self.regs[i] = enabled;
            }
            0x3c | 0x3d if reg==0x3c || v==0xa5 => {
                if reg==0x3c { self.regs[i] = v&15; }
                let seconds = u32::from_le_bytes(self.regs[0x38..0x3c].try_into().unwrap())&0x7fffffff;
                self.timer = (self.regs[0x3c]&8!=0 && seconds!=0).then(|| now.saturating_add(u64::from(seconds)*CPU_HZ));
                if self.timer.is_none() { self.regs[0x3c] &= !8; }
            }
            0x53 if v&128!=0 && v&31<=4 => {
                self.regs[i] = v&127;
                self.regs[0x10] |= 1<<(v&31);
                self.regs[0x11] |= 1<<(v&31);
            }
            8 | 9 | 0x10 | 0x11 | 0x13..=0x17 | 0x19 | 0x30..=0x35 | 0x38..=0x3b |
            0x43..=0x45 | 0x49 | 0x4a | 0xa0..=0xbf => self.regs[i] = v,
            _ => {}
        }
        self.refresh_irq();
    }
    pub(super) fn read(&mut self, reg: u8) -> u8 {
        match reg {
            4 => self.source_bits(),
            10 => self.deadline.map_or(0,|d| d.saturating_sub(self.now).div_ceil(CPU_HZ) as u8),
            0x12 => self.pins,
            0x22 | 0x23 => self.battery_mv.to_le_bytes()[usize::from(reg-0x22)],
            0x24 | 0x25 => (5000*u16::from(self.vbus)).to_le_bytes()[usize::from(reg-0x24)],
            0x26 | 0x27 => self.out_mv().to_le_bytes()[usize::from(reg-0x26)],
            0x38..=0x3b if self.timer.is_some() => self.timer.unwrap().saturating_sub(self.now).div_ceil(CPU_HZ).to_le_bytes()[usize::from(reg-0x38)],
            0x48 => u8::from(std::mem::take(&mut self.event))<<7 | u8::from(self.key),
            _ => self.regs[reg as usize],
        }
    }
}
