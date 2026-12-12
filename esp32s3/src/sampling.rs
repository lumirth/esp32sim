//! S3 TRM v1.8 figures 6.4-1/2 and ch. 38. ESP-IDF v5.5.1 S3
//! gpio_reg.h, io_mux_reg.h, gpio_sig_map.h, pcnt_reg.h and system_reg.h.
//! Sample before applying new drives at the same reference timestamp.
use crate::periph::{Peripherals,CPU_HZ};
use esp_periph::{Gpio,Pcnt,PcntLayout};

#[derive(Default)]
pub(crate) struct Sampling {
    filter: u64,
    history: [u64;2],
    qualified: u64,
    // Each stage has independent falling/rising select masks.
    stage: [[u64;2];2],
    first: u64,
    counters: Counters,
}
fn replace(word:&mut u64, mask:u64, data:u64) { *word = (*word & !mask) | (data & mask); }

impl Sampling {
    pub fn configure(&mut self, gpio:&mut Gpio, pin:usize, mux:u32) {
        let bit = 1u64<<pin;
        let enabled = mux & 512 != 0;
        let cfg = gpio.pin[pin];
        let filter = enabled && mux & (1<<15)!=0;
        let mut changed = filter!=(self.filter&bit!=0);
        replace(&mut self.filter,bit,if filter { bit } else { 0 });
        let mut sampled = filter;
        for (stage,select) in self.stage.iter_mut().zip([cfg>>3&3,cfg&3]) {
            let next = if enabled && select!=0 { bit } else { 0 };
            sampled |= next!=0;
            for (edge,mask) in stage.iter_mut().enumerate() {
                let value = if usize::from(select>=2)==edge { next } else { 0 };
                changed |= (*mask&bit)!=value;
                replace(mask,bit,value);
            }
        }
        replace(&mut gpio.sampled,bit,if sampled || !enabled { bit } else { 0 });
        if !sampled { gpio.publish(bit,if enabled {gpio.pad_levels()} else {0},bit); }
        if changed {
            for state in [&mut self.first,&mut self.qualified,&mut self.history[0]] {
                replace(state,bit,gpio.input);
            }
            replace(&mut self.history[1],bit,gpio.input);
        }
    }
    pub fn resume(&mut self, gpio:&mut Gpio, pcnt:&Pcnt) {
        let [a,b] = self.stage;
        let raw = gpio.pad_levels();
        self.history = [raw;2];
        self.qualified = raw;
        self.first = raw;
        replace(&mut gpio.input,self.filter | a[0] | a[1] | b[0] | b[1],raw);
        self.counters.configure(pcnt,gpio,true,self.counters.active);
    }
    fn busy(&self, gpio:&Gpio) -> bool {
        let [a,b] = self.stage;
        let mask = self.filter | a[0] | a[1] | b[0] | b[1];
        if mask==0 { return false; }
        let raw = gpio.pad_levels();
        (raw^gpio.input)&mask!=0 || (raw^self.first)&(a[0]|a[1])!=0 ||
            ((raw^self.history[0]) | (raw^self.history[1]) | (raw^self.qualified))&self.filter!=0
    }
    fn sample(&mut self, gpio:&mut Gpio, rising:bool) -> bool {
        let edge = usize::from(rising);
        let [a,b] = self.stage;
        let raw = gpio.pad_levels();
        let mut data = raw;
        replace(&mut data,self.filter,self.qualified);
        // Same-edge flops see the old upstream value, including the filter output.
        let mut next = data;
        replace(&mut next,a[0]|a[1],self.first);
        replace(&mut self.first,a[edge],data);
        if rising {
            let stable = !(raw^self.history[0] | raw^self.history[1]);
            replace(&mut self.qualified,self.filter & stable,raw);
            self.history = [raw,self.history[0]];
        }
        let mut out = raw;
        replace(&mut out,self.filter,self.qualified);
        replace(&mut out,a[0]|a[1],self.first);
        replace(&mut out,b[0]|b[1],gpio.input);
        replace(&mut out,b[edge],next);
        gpio.publish(self.filter | a[0] | a[1] | b[0] | b[1],out,u64::MAX)
    }
}

// Signals 33..48 are grouped as pulse 0, pulse 1, control 0, control 1.
// Pause qualification and mux rewiring start from the current routed levels.
#[derive(Default)]
struct Counters {
    active: u16,
    qualified: u16,
    elapsed: [u64;16],
}
fn signal(sel:u32, input:u64) -> bool {
    let pin = sel&63;
    (if pin<49 { input&(1<<pin)!=0 } else { pin==0x38 }) ^ (sel&64!=0)
}
impl Counters {
    fn configure(&mut self, p:&Pcnt, gpio:&Gpio, running:bool, affected:u16) {
        for i in 0..16 {
            let bit = 1<<i;
            if affected&bit==0 { continue; }
            self.elapsed[i] = 0;
            self.active &= !bit;
            let sel = gpio.func_in_sel[33+i];
            if running && p.ctrl & (3<<(2*(i/4)))==0 && sel&128!=0 { self.active |= bit; }
            if sel&128==0 || signal(sel,gpio.input) { self.qualified |= bit; } else { self.qualified &= !bit; }
        }
    }
    fn pending(&self, gpio:&Gpio) -> u16 {
        let mut mask = self.active;
        let mut pending = 0;
        while mask!=0 {
            let i = mask.trailing_zeros() as usize;
            mask &= mask-1;
            if signal(gpio.func_in_sel[33+i],gpio.input)!=(self.qualified&(1<<i)!=0) || self.elapsed[i]!=0 {
                pending |= 1<<i;
            }
        }
        pending
    }
    // One period costs CPU_HZ units. DFS changes the rate of accumulation.
    fn width(p:&Pcnt, i:usize) -> u64 {
        let cfg = p.conf[i/4][0];
        if cfg&1024==0 { 0 } else { u64::from(cfg&1023)*CPU_HZ }
    }
    fn deadline(&self, p:&Pcnt, gpio:&Gpio) -> Option<u64> {
        let mut pending = self.pending(gpio);
        let mut next = None;
        while pending!=0 {
            let i = pending.trailing_zeros() as usize;
            pending &= pending-1;
            let remaining = Self::width(p,i).saturating_sub(self.elapsed[i]).max(1);
            next = Some(remaining.min(next.unwrap_or(u64::MAX)));
        }
        next
    }
    fn observe(&mut self, p:&mut Pcnt, gpio:&Gpio, delta:u64) {
        let mut pending = self.pending(gpio);
        let mut events = 0u16;
        while pending!=0 {
            let i = pending.trailing_zeros() as usize;
            pending &= pending-1;
            let bit = 1<<i;
            let high = signal(gpio.func_in_sel[33+i],gpio.input);
            if high==(self.qualified&bit!=0) { self.elapsed[i]=0; continue; }
            self.elapsed[i] += delta;
            if self.elapsed[i]<Self::width(p,i) { continue; }
            self.elapsed[i]=0;
            self.qualified ^= bit;
            if i%4<2 { events |= bit; }
        }
        while events!=0 {
            let i = events.trailing_zeros();
            events &= events-1;
            p.channel_edge((i/4) as usize,i%4,self.qualified&(1<<i)!=0,self.qualified&(4<<i)!=0);
        }
    }
}

impl Peripherals {
    pub(crate) fn reset_counters(&mut self) {
        self.pcnt = Pcnt::new(PcntLayout::S3);
        self.pcnt.ctrl = 0x55;
        for cfg in &mut self.pcnt.conf[..4] { cfg[0]=0x3c10; }
    }
    pub(crate) fn input_config(&mut self, addr:u32, ctrl_changes:u32) {
        let Some(r) = self.clock.rates.as_mut() else { return };
        let mask = match addr {
            0x6000_9004..=0x6000_90c4 | 0x6000_4074..=0x6000_4134 => {
                let pin = if addr>=0x6000_9004 { (addr-0x6000_9004)/4 } else { (addr-0x6000_4074)/4 };
                r.sampling.configure(&mut self.gpio,pin as usize,self.io_mux.read(4+pin*4));
                return;
            }
            0x6000_41d8..=0x6000_4214 => 1<<((addr-0x6000_41d8)/4),
            0x6001_7000..=0x6001_702c if (addr-0x6001_7000).is_multiple_of(12) => 15<<((addr-0x6001_7000)/12*4),
            0x6001_7060 => {
                // A pause or reset of one unit must leave the other three filters running.
                let mut mask = 0;
                for u in 0..4 { if ctrl_changes & (3<<(2*u))!=0 { mask |= 15<<(4*u); } }
                mask
            }
            0x600c_0018 | 0x600c_0020 => u16::MAX,
            _ => return,
        };
        let running = self.system.read(0x18)&1024!=0 && self.system.read(0x20)&1024==0;
        r.sampling.counters.configure(&self.pcnt,&self.gpio,running,mask);
    }
    pub(crate) fn input_deadline(&self) -> Option<u64> {
        let r = self.clock.rates.as_ref()?;
        let half = CPU_HZ/2;
        let pad = r.sampling.busy(&self.gpio).then(|| half-r.apb_frac%half);
        let counter = r.sampling.counters.deadline(&self.pcnt,&self.gpio);
        pad.into_iter().chain(counter).min().map(|d| d.div_ceil(r.apb_hz))
    }
    pub(crate) fn sample_inputs(&mut self, cycles:u64) -> bool {
        let Some(r) = self.clock.rates.as_mut() else { return false };
        let s = &mut r.sampling;
        let units = r.apb_frac + cycles*r.apb_hz;
        let rising = units>=CPU_HZ;
        let before = self.pcnt.irq();
        let mut changed = false;
        if s.counters.active!=0 { s.counters.observe(&mut self.pcnt,&self.gpio,cycles*r.apb_hz); }
        if s.busy(&self.gpio) && units/(CPU_HZ/2)!=r.apb_frac/(CPU_HZ/2) {
            changed = s.sample(&mut self.gpio,rising);
            if changed && s.counters.active!=0 { s.counters.observe(&mut self.pcnt,&self.gpio,0); }
        }
        self.gpio.input_changes.clear();
        changed || self.pcnt.irq()!=before
    }
}
