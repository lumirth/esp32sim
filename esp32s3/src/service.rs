//! EX276. Recorded LX7 issues in CPU cycles, bus service in active 240 MHz
//! ticks. These are sensitivity inputs. See docs/s3-service.md for limits.
use crate::{
    Machine, approximate_cache::{CacheConfig, CacheTiming},
    approximate_timing::{ApproximateCostModel, ApproximateTimingConfig},
    bus::{SocBus, MMU_ENTRIES}, periph::Peripherals,
    rough_memory::{memory_kind, MemoryConfig, MemoryKind, MemoryPrice, MemoryTiming},
};
use emu_core::{ExecutionFacts, MemoryAccessKind};

#[derive(Clone, Copy, Debug)]
pub struct Profile {
    pub issue: u32,
    /// Price an immediate integer dependency on an internal SRAM load.
    /// A two-cycle issue slot already leaves one cycle before the consumer.
    pub sram_load_use: bool,
    pub taken_branch: u32,
    pub trap: u32,
    /// CPU service prices. Flash and PSRAM prices also apply to DMA.
    pub memory: MemoryConfig,
    /// DMA transfer unit on internal RAM, independent of LX7 issue.
    pub dma_sram: MemoryPrice,
    /// At a simultaneous wire and memory boundary, consume the wire edge first.
    pub wire_first: bool,
}

impl Profile {
    /// Hypothetical quad SDR and octal DDR payloads, both at 80 MHz.
    /// CPU SRAM accesses add zero service in the absence of contention,
    /// following the independent-load case in tests/fixtures/sram-cost-receipt.json.
    /// DMA assumes one 32-bit internal beat per 80 MHz clock.
    pub fn payload_only() -> Self {
        Self { issue: 1, sram_load_use: false, taken_branch: 3, trap: 3, wire_first: false,
            dma_sram: MemoryPrice { latency: 0, bytes_per_beat: 4, cycles_per_beat: 3 },
            memory: MemoryConfig {
                flash: MemoryPrice { latency: 0, bytes_per_beat: 1, cycles_per_beat: 6 },
                psram: MemoryPrice { latency: 0, bytes_per_beat: 2, cycles_per_beat: 3 },
                contention: true, ..Default::default()
            }
        }
    }
}

/// Install before peripheral setup or execution. Sets S3 cache port and
/// GDMA reset defaults. The returned handle reports core issue costs alone.
/// Service stalls are observable separately on the bus.
pub fn attach(m: &mut Machine, profile: Profile) -> Result<ApproximateCostModel, String> {
    if m.bus.periph.clock.rates.is_none() { return Err("call enable_clocks before service::attach".into()); }
    if [profile.issue, profile.taken_branch, profile.trap].contains(&0) {
        return Err("use positive LX7 cycle prices".into());
    }
    let model = ApproximateCostModel::new(ApproximateTimingConfig {
        issue: profile.issue, sram_load_use: profile.sram_load_use, taken_branch: profile.taken_branch, trap: profile.trap, ..Default::default()
    });
    m.set_cost_model(Box::new(model.clone()))?;
    reset_ports(&mut m.bus.periph);
    m.bus.service = Some(Box::new(Service::new(profile)));
    Ok(model)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Observations {
    /// Indexed by core. Completion of service, excluding CPU issue cost.
    pub ready: [u64; 2],
    pub cpu_wait_ticks: [u64; 2],
    /// Indexed by DCache (0) and ICache (1).
    pub fills: [u64; 2],
    pub hits: [u64; 2],
    pub writebacks: u64,
    pub dma_wait_ticks: u64,
    pub tx_read: u64,
    pub rx_written: u64,
    pub shifted: u64,
    pub occupancy: usize,
    pub high_water: usize,
    pub lost: u64,
    pub unsupported: Option<&'static str>,
}

impl SocBus {
    pub(crate) fn digital_time(&self) -> u64 { self.cycles - self.peripheral_clock_offset() }
    pub fn observations(&self) -> Option<Observations> { self.service.as_ref().map(|s| s.stats) }
}

// IDF v5.5.1 esp32s3 extmem_reg.h and gdma_reg.h. The shared
// peripheral defaults also serve other chips and unclocked runs.
pub(crate) fn reset_ports(p: &mut Peripherals) {
    for off in [4,0x64] { p.extmem.write(off,3); }
    p.system.ram.write(0x1c,p.system.read(0x1c) & !(1<<6));
    p.system.ram.write(0x24,p.system.read(0x24) | (1<<6));
    for c in &mut p.gdma.out { c.conf0 = 1<<3; }
}

pub(crate) struct Service {
    pub profile: Profile,
    pub stats: Observations,
    pub grants: crate::bus::Arbiter,
    memory: MemoryTiming,
    cache: [Option<CacheTiming>; 2],
    busy: [u64; 2],
}

impl Service {
    fn new(profile: Profile) -> Self {
        Self { profile, grants: Default::default(), stats: Observations::default(), memory: MemoryTiming::new(profile.memory),
            cache: [None,None], busy: [0;2] }
    }

    pub fn reset(&mut self) { *self = Self::new(self.profile); }

    // ESP-IDF v5.5.1 extmem_reg.h. Conservative whole-cache invalidation
    // on sync. The existing functional bus has no stale cache data to flush.
    pub fn control(&mut self, address: u32, value: u32) {
        match address {
            0x600c4000 | 0x600c4060 => {
                let i = usize::from(address == 0x600c4060);
                if value & 1 == 0 || self.cache[i].as_ref().is_some_and(|c|
                    geometry(i, value).map_or(true, |g| g.line_bytes != c.config().line_bytes || g.capacity_bytes != c.config().capacity_bytes)) {
                    self.cache[i] = None;
                }
            }
            0x600c4028 if value & 3 != 0 => self.cache[0] = None,
            0x600c4088 if value & 1 != 0 => self.cache[1] = None,
            _ => {}
        }
    }

    pub fn account(&mut self, facts: &ExecutionFacts<'_>, p: &Peripherals, mmu: &[u32; MMU_ENTRIES], now: u64) -> Result<(),String> {
        if let Some(reason) = self.stats.unsupported { return Err(reason.into()); }
        let core = facts.core;
        let mut at = now;
        for a in facts.accesses.iter().filter(|a| a.fault.is_none()) {
            let fetch = a.kind == MemoryAccessKind::Fetch;
            let mut left = if fetch { facts.outcome.length.max(1) } else { a.width } as u32;
            let mut addr = a.address;
            while left != 0 {
                let Some(kind) = memory_kind(addr, mmu) else { break };
                if !matches!(kind, MemoryKind::Flash | MemoryKind::Psram) {
                    let charge = self.memory.access(at,kind,left);
                    self.stats.cpu_wait_ticks[core] += charge.wait_cycles;
                    at = charge.finish;
                    break;
                }
                let i = usize::from(fetch);
                let off = if fetch { 0x60 } else { 0 };
                let ctrl = p.extmem.read(off);
                if ctrl & 1 == 0 || p.extmem.read(off+4) & (1<<core) != 0 {
                    return Err(format!("cache unavailable at {addr:#x}: enable EXTMEM cache and open core {core} port before mapped accesses"));
                }
                let geometry = geometry(i,ctrl)?;
                let cache = self.cache[i].get_or_insert_with(|| CacheTiming::new(geometry));
                let line = geometry.line_bytes;
                let n = left.min(line - addr % line);
                let entry = mmu[((addr & 0x1ff_ffff)>>16) as usize];
                let tag = ((entry & 0x3fff)<<16) | (addr & 0xffff) | (u32::from(kind == MemoryKind::Psram)<<30);
                let result = cache.access(tag,n,a.kind == MemoryAccessKind::Write);
                self.stats.cpu_wait_ticks[core] += self.busy[i].saturating_sub(at);
                at = at.max(self.busy[i]);
                self.stats.fills[i] += result.line_fills;
                self.stats.hits[i] += result.hits;
                self.stats.writebacks += result.dirty_writebacks;
                for _ in 0..result.dirty_writebacks {
                    let charge = self.memory.access(at,MemoryKind::Psram,line);
                    self.stats.cpu_wait_ticks[core] += charge.wait_cycles;
                    at = charge.finish;
                }
                if result.line_fills != 0 {
                    let charge = self.memory.access(at,kind,line);
                    self.stats.cpu_wait_ticks[core] += charge.wait_cycles;
                    at = charge.finish;
                }
                self.busy[i] = at;
                addr += n;
                left -= n;
            }
        }
        if let Some(emu_core::ControlEvent { kind: emu_core::ControlEventKind::Cache(op), .. }) = facts.outcome.control {
            use emu_core::CacheOperation::*;
            match op {
                DataHitWritebackInvalidate | DataHitInvalidate | DataIndexInvalidate => self.cache[0] = None,
                InstructionHitInvalidate | InstructionIndexInvalidate => self.cache[1] = None,
                _ => {}
            }
        }
        self.stats.ready[core] = at;
        Ok(())
    }

    pub fn dma(&mut self, now: u64, kind: MemoryKind, bytes: u32) -> u64 {
        let price = if kind == MemoryKind::Psram { self.profile.memory.psram } else { self.profile.dma_sram };
        let charge = self.memory.reserve(now,kind,bytes,price.cycles(bytes).max(1));
        self.stats.dma_wait_ticks += charge.wait_cycles;
        charge.finish
    }
}

fn geometry(i: usize, ctrl: u32) -> Result<CacheConfig,String> {
    let large = ctrl & 4 != 0;
    let line_bytes = 16 << ((ctrl >> 3) & if i == 1 { 1 } else { 3 });
    if (large && line_bytes == 16) || line_bytes > 64 {
        return Err("choose a supported S3 cache size and line length (TRM 4.3.3.2)".into());
    }
    Ok(CacheConfig { capacity_bytes: (32768 >> i) << usize::from(large), line_bytes,
        ways: 4, hit_cycles: 0, fill_cycles: 0, writeback_cycles: 0 })
}
