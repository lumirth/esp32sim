//! Native S3 reference time, in 1/240 MHz ticks. The clocked chip and its board
//! share one input stream across CPU frequency switches, light sleep and reset.
use crate::{Machine, Stop, bus::SocBus};
use esp_soc::SocBus as _;

impl SocBus {
    /// After Stop::SwReset from a power cut, advance only the board until
    /// CHIP_PU releases or the host deadline arrives. Reboot only on true.
    pub fn advance_power_off(&mut self, until: u64) -> Result<bool,&'static str> {
        use esp_soc::board::ProcessorPower;
        self.flush_ticks();
        if until<self.cycles || self.periph.clock.rates.is_none() {
            return Err("choose a future deadline on a clocked board");
        }
        loop {
            self.board.advance_to(self.cycles);
            match self.board.processor_power() {
                ProcessorPower::Running => return Err("advance_power_off requires a board power cut"),
                ProcessorPower::ColdStart(_) => return Ok(true),
                ProcessorPower::Starting => { self.flash_power(true); }
                ProcessorPower::Off => { self.flash_power(false); }
            }
            self.request_reset(1);
            if self.cycles==until { return Ok(false); }
            self.cycles = until.min(self.board.next_deadline().unwrap_or(u64::MAX));
            self.deliver_inputs();
        }
    }

    /// Drive a digital input, or release it with None. Simultaneous changes
    /// follow board outputs, then insertion order. Use one driver per pin.
    pub fn schedule_gpio(&mut self, at: u64, pin: u8, level: Option<bool>) -> Result<(), &'static str> {
        if at < self.cycles { return Err("schedule GPIO at or after current reference time"); }
        if pin >= self.periph.gpio.pins { return Err("choose an input within the simulated GPIO bank"); }
        let r = self.periph.clock.rates.as_mut().ok_or("enable_clocks before scheduling GPIO")?;
        let index = r.inputs_due.partition_point(|e| e.0 <= at);
        r.inputs_due.insert(index,(at,pin,level));
        if at == self.cycles { self.deliver_inputs(); }
        Ok(())
    }

    pub(crate) fn deliver_inputs(&mut self) {
        self.flush_ticks();
        loop {
            let r = self.periph.clock.rates.as_mut().unwrap();
            if !r.inputs_due.front().is_some_and(|e| e.0 <= self.cycles) { break; }
            let (_,pin,level) = r.inputs_due.pop_front().unwrap();
            match level {
                Some(high) => self.gpio_set_input(pin,high),
                None => self.gpio_release_input(pin),
            }
        }
    }
}

/// Sleep observations accumulate across calls. Single-tick mode visits every
/// selected RTC slow edge instead of jumping to the next wake candidate.
#[derive(Default)]
pub struct Timeline {
    pub single_tick: bool,
    pub advances: u64,
    pub timer: u32,
    pub gpio: u32,
}

impl Timeline {
    /// Use independent core-ready times and a constant instruction cost.
    /// A batch of one issues at most one instruction per core at each boundary.
    pub fn batched(machine: &mut Machine, cpi: u32, quantum: u32) -> Result<Self, String> {
        machine.set_approximate_jit_timing(cpi,quantum)?;
        machine.set_approximate_jit_frontiers(true)?;
        Ok(Self::default())
    }

    /// Run to the first CPU boundary at or after an absolute reference time,
    /// or exactly to that time while asleep. Surface unexpected stops and resets.
    pub fn run_to(&mut self, machine: &mut Machine, until: u64) -> Result<(), Stop> {
        if machine.bus.periph.clock.rates.is_none() || !machine.has_independent_timing() {
            return Err(Stop::CostModelLifecycle {
                kind: emu_core::LifecycleKind::Attach,
                reason: "use enable_clocks or board::k150::machine, then Timeline::batched or set_cost_model before boot".into(),
            });
        }
        let limit = std::mem::replace(&mut machine.max_cycles, until);
        let result = self.advance(machine,until);
        machine.max_cycles = limit;
        result
    }

    fn advance(&mut self, m: &mut Machine, until: u64) -> Result<(), Stop> {
        while m.bus.cycles < until {
            if m.bus.sw_reset() { return Err(Stop::SwReset); }
            if m.bus.periph.rtc.light_sleep_requested() {
                let start = m.bus.cycles;
                let cause = m.bus.advance_light_sleep(until,self.single_tick);
                self.advances += 1;
                self.timer += (cause >> 3) & 1;
                self.gpio += (cause >> 2) & 1;
                if m.bus.sw_reset() { return Err(Stop::SwReset); }
                if start == m.bus.cycles && cause == 0 { return Err(Stop::Halted); }
            } else {
                let stop = m.run_until(u64::MAX, |bus| bus.periph.rtc.light_sleep_requested());
                if !matches!(stop, Stop::Halted) || (m.bus.cycles < until && !m.bus.periph.rtc.light_sleep_requested()) {
                    return Err(stop);
                }
            }
        }
        m.bus.flush_ticks();
        if m.bus.sw_reset() { return Err(Stop::SwReset); }
        Ok(())
    }
}
