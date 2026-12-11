//! M5PM1 manual v1.9 sections IV–V. HW5/SW6 register profile.
use crate::periph::CPU_HZ;
pub struct Pm1 {
    pub vbus: bool,
    pub battery_mv: u16,
    pub grove_in: bool,
    pub resets: u64,
    pub(super) regs: [u8;256],
    pub(super) deadline: Option<u64>,
    key: bool,
    event: bool,
    last_address: u64,
    retry_until: Option<u64>,
}
impl Pm1 {
    pub fn new(vbus: bool, battery_mv: u16) -> Self {
        let mut regs = [0;256];
        for (i,v) in [(0,0x50),(1,0x20),(2,5),(3,6),(6,0x17),(8,0x40),(0x13,31),(0x49,0x2a)] { regs[i] = v; }
        Self { regs,vbus,battery_mv,grove_in:false,resets:0,deadline:None,key:false,event:false,last_address:0,retry_until:None }
    }
    pub fn power_key(&mut self, down: bool) { self.event |= down && !self.key; self.key = down; }
    /// High push-pull output. A released open drain cannot source the enable.
    pub fn output(&self, pin: u8) -> bool { self.drive(pin)==Some(true) }
    pub(super) fn drive(&self, pin: u8) -> Option<bool> {
        if pin > 4 || self.regs[0x10] & (1<<pin)==0 { return None; }
        let mux = self.regs[0x16 + usize::from(pin/4)] >> ((pin % 4)*2) & 3;
        let high = self.regs[0x11] & (1<<pin) != 0;
        (mux==0 && (!high || self.regs[0x13] & (1<<pin)==0)).then_some(high)
    }
    pub(super) fn advance(&mut self, now: u64) {
        if self.deadline.is_some_and(|d| now >= d) {
            let mut next = Self::new(self.vbus,self.battery_mv);
            next.resets = self.resets + 1;
            next.key = self.key;
            next.grove_in = self.grove_in;
            next.regs[6] = next.regs[6] & !1 | self.regs[6] & 1;
            next.last_address = now;
            let held = self.regs[7] & 31;
            for i in [0x10,0x11,0x13] { next.regs[i] = next.regs[i] & !held | self.regs[i] & held; }
            *self = next;
        }
    }
    pub(super) fn address(&mut self, now: u64) -> bool {
        let timeout = u64::from(self.regs[9] & 15) * CPU_HZ;
        if timeout != 0 && now.saturating_sub(self.last_address) >= timeout && self.retry_until.is_none_or(|d| now >= d) {
            self.retry_until = Some(now + CPU_HZ*3/10);
            return false;
        }
        self.retry_until = None;
        self.last_address = now;
        true
    }
    pub(super) fn write(&mut self, reg: u8, v: u8, now: u64) {
        match reg {
            0..=4 | 0x12 | 0x22 | 0x23 | 0x48 => return,
            0x0b if v != 0xa5 => return,
            0x0b => {}
            0x53 if v&0x80 != 0 && v&31 <= 4 => {
                self.regs[0x53] = v&127;
                self.regs[0x10] |= 1<<(v&31);
                self.regs[0x11] |= 1<<(v&31);
            }
            _ => self.regs[reg as usize] = v,
        }
        if matches!(reg,0x0a | 0x0b) {
            let count = self.regs[0x0a];
            self.deadline = (count != 0).then(|| now + u64::from(count)*CPU_HZ);
        }
    }
    pub(super) fn read(&mut self, reg: u8) -> u8 {
        match reg {
            4 => u8::from(self.battery_mv != 0)<<2 | u8::from(self.grove_in && self.regs[6]&8==0)<<1 | u8::from(self.vbus),
            0x22 | 0x23 => self.battery_mv.to_le_bytes()[usize::from(reg-0x22)],
            0x48 => u8::from(std::mem::take(&mut self.event))<<7 | u8::from(self.key),
            _ => self.regs[reg as usize],
        }
    }
}
