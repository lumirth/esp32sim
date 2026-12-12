//! Fixed specimen inputs. PICO-1 table 3-4 specifies logic guarantees,
//! not trip points or their distribution. See docs/k150-power.md.
use super::{CPU_HZ, SocBus, EXPANSION_G5};
use crate::{bus::FlashTiming,clocks::Oscillators};

#[derive(Clone,Copy)]
pub struct Unit {
    pub rc_fast_hz: u32,
    pub rc_slow_hz: u32,
    pub flash: FlashTiming,
    pub imu_ready_us: u32,
    pub l2_mv: u16,
    pub ramp_us: u32,
    pub chip_pu_tau_us: u32,
    pub chip_pu_ratio: f64,
    pub pull_ohm: u32,
    pub pad_pf: f64,
    pub leakage_na: i16,
    pub rising: f64,
    pub falling: f64,
    /// Optional PYG4 sampling period and phase, in reference ticks while L2 is on.
    /// Zero period observes all transitions. Sensitivity inputs, not PM1 specifications.
    pub pm_scan_ticks: u32,
    pub pm_scan_phase: u32,
    /// Unpowered R6 rail, absent any PM1 pull. None holds the previous sample.
    pub unpowered_int1: Option<bool>,
}
impl Default for Unit {
    fn default() -> Self {
        Self { rc_fast_hz:17_500_000,rc_slow_hz:136_000,flash:FlashTiming::TYPICAL,imu_ready_us:20_000,
            l2_mv:3300,ramp_us:0,chip_pu_tau_us:10_000,chip_pu_ratio:0.5,pull_ohm:45_000,pad_pf:2.,
            leakage_na:0,rising:0.5,falling:0.5,pm_scan_ticks:0,pm_scan_phase:0,unpowered_int1:None }
    }
}
impl Unit {
    pub(super) fn clocks(self) -> Result<Oscillators,&'static str> {
        if !(0.25..=0.75).contains(&self.chip_pu_ratio) || !(0.25..=0.75).contains(&self.falling)
            || !(self.falling..=0.75).contains(&self.rising) || !self.pad_pf.is_finite() || self.pad_pf<=0.
            || self.pull_ohm==0 || self.chip_pu_tau_us==0 || !(3000..=3600).contains(&self.l2_mv)
            || self.leakage_na.unsigned_abs()>50 || self.rc_slow_hz==0 || self.rc_fast_hz==0 {
            return Err("choose powered PICO-1 conditions, positive clock/RC values and ordered thresholds within 25–75%");
        }
        Ok(Oscillators { rc_fast:self.rc_fast_hz,rc_slow:self.rc_slow_hz,xtal32k:0 })
    }
    pub fn reset_ticks(self) -> u64 {
        let us = f64::from(self.ramp_us)-f64::from(self.chip_pu_tau_us)*(-self.chip_pu_ratio).ln_1p();
        (us*(CPU_HZ/1_000_000) as f64).ceil() as u64
    }
}

/// A piecewise constant current into the pin, positive toward VDD.
/// The caller owns external capacitance and the initial capacitor voltage.
#[derive(Clone,Copy,Debug)]
pub struct Pad {
    pub mv: f64,
    pub high: bool,
    pub load_pf: f64,
}
impl Pad {
    /// Integrate one interval with fixed pulls. Split at every pad configuration
    /// change. Reject an active driver or a trajectory outside the supply rails.
    /// IO_MUX GPIO5, ESP-IDF v5.5.1 soc/io_mux_reg.h, FUN_WPU/WPD/IE.
    pub fn segment(&mut self, unit: Unit, bus: &mut SocBus, start: u64, end: u64, na: f64) -> Result<(),&'static str> {
        let p = &bus.periph;
        let mux = p.io_mux.read(4+4*u32::from(EXPANSION_G5));
        if (mux>>12)&7!=1 || mux&512==0 || p.gpio.enable&(1<<EXPANSION_G5)!=0 {
            return Err("select G5 as a digital GPIO input with output disabled");
        }
        let vdd = f64::from(unit.l2_mv);
        if start<bus.cycles || end<=start || !na.is_finite() || !self.load_pf.is_finite() || self.load_pf<0. || !(0.0..=vdd).contains(&self.mv) {
            return Err("supply a future interval, finite current, nonnegative load and an in-rail initial voltage");
        }
        let up = f64::from(mux>>8&1);
        let down = f64::from(mux>>7&1);
        let pf = self.load_pf+unit.pad_pf;
        let current = na+f64::from(unit.leakage_na);
        let dt = (end-start) as f64 * 1e6/CPU_HZ as f64;
        let target = if self.high { unit.falling } else { unit.rising } * vdd;
        let (last,t) = if up+down==0. {
            let dv = current/pf;
            (self.mv+dt*dv,(target-self.mv)/dv)
        } else {
            let r = f64::from(unit.pull_ohm)/(up+down);
            let limit = vdd*up/(up+down)+current*r*1e-6;
            let tau = r*pf*1e-6;
            (limit+(self.mv-limit)*(-dt/tau).exp(),-tau*((target-limit)/(self.mv-limit)).ln())
        };
        if !(0.0..=vdd).contains(&last) { return Err("split at the rail, clamp conduction is unmodeled"); }
        bus.schedule_gpio(start,EXPANSION_G5,Some(self.high))?;
        if (self.high && last<=target && last<self.mv) || (!self.high && last>=target && last>self.mv) {
            let ticks = (t.max(0.)*CPU_HZ as f64/1e6).ceil() as u64;
            bus.schedule_gpio(start.saturating_add(ticks).min(end),EXPANSION_G5,Some(!self.high))?;
            self.high = !self.high;
        }
        self.mv = last;
        Ok(())
    }
}
