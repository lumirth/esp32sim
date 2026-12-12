//! S3 TRM v1.8 ch. 7, 10, 11. ESP-IDF 5.5.1 soc/esp32s3/register/soc/{system,
//! rtc_cntl,timer_group}_reg.h, clk_tree_defs.h and esp_hw_support/port/esp32s3/rtc_time.c.
//! One reference unit is 1/240 MHz. Only the CPU-facing side deals in CPU cycles.
use emu_core::{ClockDomain, ClockTree};
use crate::periph::CPU_HZ;

/// Physical clock inputs, in Hz. Zero for an absent optional crystal.
#[derive(Clone, Copy, Debug)]
pub struct Oscillators {
    pub rc_fast: u32,
    pub rc_slow: u32,
    pub xtal32k: u32,
}
impl Default for Oscillators {
    fn default() -> Self { Self { rc_fast: 17_500_000, rc_slow: 136_000, xtal32k: 0 } }
}

#[derive(Default)]
struct Calibration {
    config: u32,
    timeout: u32,
    result: u32,
    elapsed: u64,
    active: bool,
}
impl Calibration {
    fn read(&self, off: u32) -> Option<u32> {
        match off { 0x68 => Some(self.config), 0x6c => Some(self.result), 0x80 => Some(self.timeout), _ => None }
    }
    fn write(&mut self, off: u32, v: u32) -> bool {
        match off {
            0x68 => {
                let start = (1 << 31) | (1 << 12);
                let rising = v & !self.config & start != 0;
                self.config = (v & !(1 << 15)) | (self.config & (1 << 15));
                if rising {
                    self.config &= !(1 << 15);
                    self.timeout &= !1;
                    self.elapsed = 0;
                    self.active = true;
                } else if v & start == 0 { self.active = false; }
            }
            0x80 => self.timeout = (v & !127) | (self.timeout & 1),
            0x6c => {}
            _ => return false,
        }
        true
    }
    fn advance(&mut self, xtal: u64, sources: [u64; 3]) {
        if !self.active { return; }
        // The calibration mux has a different encoding from ANA_CLK_RTC_SEL.
        let hz = sources.get((self.config >> 13 & 3) as usize).copied().unwrap_or(0);
        let count = u64::from(self.config >> 16 & 0x7fff);
        let period = (count * 40_000_000 * 256).checked_div(hz).unwrap_or(u64::MAX).max(1);
        let timeout = u64::from(self.timeout >> 7);
        self.elapsed += xtal;
        if timeout != 0 && timeout < period && self.elapsed >= timeout {
            self.timeout |= 1;
            self.active = false;
        } else if self.elapsed >= period {
            self.result = (period as u32) << 7;
            self.config |= 1 << 15;
            self.elapsed %= period;
            self.active = self.config & (1 << 12) != 0;
        }
    }
}

const DEN: u64 = CPU_HZ * 256;
/// Fractional phases are independent of the currently selected RTC mux.
pub(crate) struct Rates {
    pub inputs: Oscillators,
    pub cpu_hz: u64,
    pub apb_hz: u64,
    pub active: u64,
    pub wrote: bool,
    pub inputs_due: std::collections::VecDeque<(u64,u8,Option<bool>)>,
    cpu_frac: u64,
    pub(crate) apb_frac: u64,
    pub(crate) sampling: crate::sampling::Sampling,
    phase: [u64; 3],
    rtc_cfg: u32,
    cal: [Calibration; 2],
    pub sleep_start: Option<u64>,
    pub residency: [u64; 6],
}
impl Rates {
    pub fn new(inputs: Oscillators) -> Self {
        Self { inputs, cpu_hz: 40_000_000, apb_hz: 40_000_000, active: 0, wrote: false, inputs_due: Default::default(), cpu_frac: 0, apb_frac: 0, sampling: Default::default(),
            phase: [0; 3], rtc_cfg: 0, cal: Default::default(), sleep_start: None, residency: [0; 6] }
    }
    pub fn inherit_timeline(&mut self, old: Self) {
        self.phase = old.phase;
        self.active = old.active;
        self.inputs_due = old.inputs_due;
    }
    pub fn next_input(&self) -> u64 { self.inputs_due.front().map_or(u64::MAX, |e| e.0) }
    pub fn configure(&mut self, system: u32, pll: u32, rtc: u32) {
        self.rtc_cfg = rtc;
        let hz = match system >> 10 & 3 {
            0 => 40_000_000 / (1 + u64::from(system & 1023)),
            1 => match pll & 3 { 0 => 80_000_000, 1 => 160_000_000, 2 => 240_000_000, _ => return },
            2 => (u64::from(self.inputs.rc_fast) / (1 + u64::from(system & 1023))).max(1),
            _ => return,
        };
        let hz = hz.min(CPU_HZ);
        if hz != self.cpu_hz {
            self.cpu_frac = self.cpu_frac * hz / self.cpu_hz;
            self.cpu_hz = hz;
            self.apb_hz = hz.min(80_000_000);
        }
    }
    pub fn elapsed(&mut self, cycles: u32) -> u64 {
        self.active += u64::from(cycles);
        let scaled = u64::from(cycles) * CPU_HZ + self.cpu_frac;
        self.cpu_frac = scaled % self.cpu_hz;
        let elapsed = scaled / self.cpu_hz;
        let i = match self.cpu_hz { 10_000_000 => 0, 40_000_000 => 1, 80_000_000 => 2, 160_000_000 => 3, 240_000_000 => 4, _ => 5 };
        self.residency[i] += elapsed;
        elapsed
    }
    pub fn cpu_budget(&self, delta: u64) -> u64 {
        (u128::from(delta) * u128::from(self.cpu_hz)).saturating_sub(self.cpu_frac.into()).div_ceil(CPU_HZ.into()) as u64
    }
    fn sources(&self) -> [u64; 3] {
        [u64::from(self.inputs.rc_slow) * 256, u64::from(self.inputs.xtal32k) * 256,
         if self.rtc_cfg & 0xc0 == 0 { u64::from(self.inputs.rc_fast) } else { 0 }]
    }
    pub fn until_slow(&self, edges: u64) -> u64 {
        let i = (self.rtc_cfg >> 30) as usize;
        let Some(&rate) = self.sources().get(i) else { return u64::MAX };
        if rate == 0 { return u64::MAX; }
        (u128::from(edges) * u128::from(DEN)).saturating_sub(self.phase[i].into()).div_ceil(rate.into()).min(u64::MAX.into()) as u64
    }
    pub fn slow(&mut self, elapsed: u64) -> u64 {
        let mut edges = 0;
        for (i, rate) in self.sources().into_iter().enumerate() {
            let units = u128::from(self.phase[i]) + u128::from(elapsed) * u128::from(rate);
            self.phase[i] = (units % u128::from(DEN)) as u64;
            if i == (self.rtc_cfg >> 30) as usize { edges = (units / u128::from(DEN)) as u64; }
        }
        edges
    }
    fn calibration(&self, addr: u32) -> Option<usize> {
        match addr >> 12 { 0x6001f => Some(0), 0x60020 => Some(1), _ => None }
    }
    pub fn read(&self, addr: u32) -> Option<u32> { self.cal[self.calibration(addr)?].read(addr & 4095) }
    pub fn write(&mut self, addr: u32, v: u32) -> bool {
        let Some(i) = self.calibration(addr) else { return false };
        self.cal[i].write(addr & 4095, v)
    }
}

pub(crate) struct Clocks {
    pub fixed: ClockTree<4>,
    pub rates: Option<Box<Rates>>,
}
impl Clocks {
    pub fn cycles(&self) -> u64 { self.fixed.cycles() }
    pub fn advance(&mut self, divs: &[(ClockDomain, u64); 4], delta: u64, mut emit: impl FnMut(ClockDomain,u64)) {
        let Some(r) = &mut self.rates else { return self.fixed.advance(divs, delta, emit); };
        let start = self.fixed.cycles();
        let xtal = (start + delta) / 6 - start / 6;
        if r.cal.iter().any(|c| c.active) {
            let [slow, ext, fast] = r.sources();
            let sources = [slow, if r.rtc_cfg & 512 != 0 { fast } else { 0 }, if r.rtc_cfg & 256 != 0 { ext } else { 0 }];
            for c in &mut r.cal { c.advance(xtal, sources); }
        }
        let units = delta * r.apb_hz + r.apb_frac;
        r.apb_frac = units % CPU_HZ;
        let slow = r.slow(delta);
        self.fixed.advance(divs, delta, |d,n| {
            if !matches!(d, ClockDomain::Apb | ClockDomain::RtcSlow | ClockDomain::Cpu) { emit(d,n); }
        });
        if units >= CPU_HZ { emit(ClockDomain::Apb, units / CPU_HZ); }
        if slow != 0 { emit(ClockDomain::RtcSlow, slow); }
        emit(ClockDomain::Cpu, delta);
    }
}

impl crate::bus::SocBus {
    /// Advance only the RTC and external board, stopping at the first wake or host boundary.
    /// ESP-IDF 5.5.1 rtc_cntl_reg.h STATE0, SLP_TIMER0/1, TIMER5, WAKEUP_STATE,
    /// gpio_reg.h GPIO_PINn_WAKEUP_ENABLE and GPIO_PINn_INT_TYPE.
    pub fn advance_light_sleep(&mut self, until: u64, single_edge: bool) -> u32 {
        use esp_periph::Device as _;
        self.flush_ticks();
        if !self.periph.rtc.light_sleep_requested() { return 0; }
        let power_down = self.periph.rtc.ram.read(0x7c) & (1<<21) != 0;
        if power_down { self.flash_power(false); }
        let rtc = &mut self.periph.rtc;
        let r = self.periph.clock.rates.as_mut().expect("enable_clocks before advancing RTC light sleep");
        let enables = rtc.ram.read(0x3c) >> 15;
        let high = rtc.ram.read(8);
        let alarm = u64::from(high & 0xffff) << 32 | u64::from(rtc.ram.read(4));
        let armed = enables & 8 != 0 && high & (1 << 16) != 0;
        let gpio_active = |pins: &esp_periph::Gpio| enables & 4 != 0 && (0..pins.pins).any(|n| {
            let cfg = pins.pin[n as usize];
            let high = pins.pad_levels()&(1<<n)!=0;
            cfg & (1 << 10) != 0 && match cfg >> 7 & 7 { 4 => !high, 5 => high, _ => false }
        });
        let start = *r.sleep_start.get_or_insert(rtc.slow_ticks);
        let minimum = start + u64::from(rtc.ram.read(0x2c) >> 8 & 255);
        let target = if gpio_active(&self.periph.gpio) { minimum } else if armed { alarm.max(minimum) } else { u64::MAX };
        let edges = target.saturating_sub(rtc.slow_ticks).min(rtc.sleep_watchdog_edges());
        let until = until.min(r.next_input()).min(self.board.next_deadline().unwrap_or(u64::MAX));
        let delta = until.saturating_sub(self.cycles).min(r.until_slow(if single_edge { edges.min(1) } else { edges }));
        self.cycles += delta;
        self.board.advance_to(self.cycles);
        rtc.tick(r.slow(delta));
        self.irq_dirty |= esp_soc::gpio::drain_board_inputs(&mut *self.board, &mut self.periph.gpio, &mut self.gpio_events, self.cycles);
        self.deliver_inputs();
        // The host trace and wake logic see the pin. PCNT has no digital
        // clocks here and must not replay these edges on its next active tick.
        self.periph.gpio.input_changes.clear();
        let gpio = gpio_active(&self.periph.gpio);
        let rtc = &mut self.periph.rtc;
        let r = self.periph.clock.rates.as_mut().unwrap();
        if self.board.take_reset_request() {
            rtc.sw_reset = true;
            rtc.reset_cause = 1;
        }
        if rtc.sw_reset {
            rtc.ram.write(0x18,rtc.ram.read(0x18) & !(1<<31));
            r.sleep_start = None;
            self.finish_flash();
            if self.board.processor_power()==esp_soc::board::ProcessorPower::Off { self.flash_power(false); }
            else if power_down { self.flash_power(true); }
            return 0;
        }
        let cause = u32::from(armed && rtc.slow_ticks >= alarm) << 3 | u32::from(gpio) << 2;
        let woke = rtc.slow_ticks >= minimum && rtc.wake_light_sleep(cause);
        if woke {
            r.sleep_start = None;
            r.sampling.resume(&mut self.periph.gpio,&self.periph.pcnt);
            self.irq_dirty = true;
            self.refresh_tick_budget();
        }
        self.finish_flash();
        if woke && power_down { self.flash_power(true); }
        if woke { cause } else { 0 }
    }
}

impl Rates {
    // APB phase at the last peripheral flush. XTAL is independent of DFS.
    pub fn spi_edges(&self, xtal: bool, start: u64, delta: u64) -> u64 {
        if xtal { (start+delta)/6 - start/6 } else { (self.apb_frac + delta*self.apb_hz)/CPU_HZ }
    }
    pub fn spi_wait(&self, xtal: bool, now: u64, edges: u64) -> u64 {
        if xtal { (6*edges).saturating_sub(now%6) }
        else { (edges*CPU_HZ).saturating_sub(self.apb_frac).div_ceil(self.apb_hz) }
    }
}
