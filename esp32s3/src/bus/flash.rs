//! ESP32-S3 series datasheet v2.2 table 5-11. Characterization points, not a
//! distribution or a minimum. IDF 5.5.1 sleep_modes.c budgets 700 us for startup.
use super::SocBus;
use esp_periph::spi_mem::FlashOp;

#[derive(Clone,Copy)]
pub struct FlashTiming {
    pub program_us: u32,
    pub erase_us: [u32;3],
    pub power_up_us: u32,
}
impl FlashTiming {
    pub const TYPICAL: Self = Self { program_us:800, erase_us:[70_000,200_000,300_000], power_up_us:700 };
    pub const SLOW: Self = Self { program_us:5000, erase_us:[500_000,2_000_000,3_000_000], ..Self::TYPICAL };
}

pub(crate) struct Die {
    timing: Option<FlashTiming>,
    op: Option<FlashOp>,
    pub done: u64,
    pub power_ready: u64,
    pub interrupted: Option<(usize,usize)>,
}
impl Default for Die {
    fn default() -> Self { Self { timing:None, op:None, done:u64::MAX,power_ready:0,interrupted:None } }
}
impl SocBus {
    pub fn enable_quad_flash_timing(&mut self, timing: FlashTiming) {
        self.die.timing = Some(timing);
        self.periph.spi1.defer_quad = true;
    }
    pub fn flash_available(&self) -> bool { self.die.op.is_none() && self.cycles >= self.die.power_ready }
    pub fn last_interrupted_flash_range(&self) -> Option<(usize,usize)> { self.die.interrupted }
    /// Removing power leaves the previous committed image as one possible outcome.
    /// Return the indeterminate span so a fault test may supply a different one.
    pub fn flash_power(&mut self, on: bool) -> Option<(usize,usize)> {
        let t = self.die.timing?;
        if on {
            if self.die.power_ready == u64::MAX { self.die.power_ready = self.cycles + u64::from(t.power_up_us)*240; }
        } else {
            if self.die.power_ready != u64::MAX { self.invalidate_tlb(); }
            self.die.power_ready = u64::MAX;
            self.die.done = u64::MAX;
            self.periph.spi1.status &= !3;
            if let Some(op) = self.die.op.take() {
                self.die.interrupted = Some(op.span());
                return self.die.interrupted;
            }
        }
        None
    }
    pub(super) fn issue_flash_command(&mut self) {
        let spi = &mut self.periph.spi1;
        if self.die.timing.is_some() {
            let psram = spi.pending_cmd & (1<<18) != 0 && spi.regs.read(0x34)&3 == 1;
            if !psram && (self.cycles < self.die.power_ready || self.die.op.is_some()) {
                // RD_STATUS is live. USR RDSR returns the same WIP in W0.
                let status = spi.pending_cmd & (1<<18) != 0 && spi.regs.read(0x20)&255 == 5 && self.cycles >= self.die.power_ready;
                if spi.pending_cmd & (1<<18) != 0 || spi.pending_cmd & (1<<31) != 0 {
                    spi.w.fill(u32::MAX);
                    if status { spi.w[0] = spi.status & 255; }
                }
                spi.pending_cmd = 0;
                return;
            }
        }
        spi.execute(&mut self.flash,&mut self.psram);
        if let (Some(t),Some(op)) = (self.die.timing,spi.submitted.take()) {
            let us = match op {
                FlashOp::Program(..) => t.program_us,
                FlashOp::Erase(_,4096) => t.erase_us[0],
                FlashOp::Erase(_,32768) => t.erase_us[1],
                FlashOp::Erase(_,65536) => t.erase_us[2],
                // Whole-chip erase time is unspecified. Use successive 64 KiB blocks.
                FlashOp::Erase(_,size) => t.erase_us[2].saturating_mul(size.div_ceil(65536) as u32),
            };
            self.die.done = self.cycles.saturating_add(u64::from(us)*240);
            self.die.op = Some(op);
            self.invalidate_tlb();
        }
        self.publish_writes();
    }
    pub(crate) fn finish_flash(&mut self) {
        if self.cycles < self.die.done { return; }
        if let Some(op) = self.die.op.take() {
            self.die.done = u64::MAX;
            self.periph.spi1.dirty.push(op.commit(&mut self.flash));
            self.periph.spi1.status &= !1;
            self.publish_writes();
        }
    }
}
