//! EX276. Hand-encoded LX7 snippets, without ROM or application firmware.
//! ESP-IDF v5.5.1 ESP32-S3 {system,extmem,interrupt_core0,gpio}_reg.h.
use emu_core::Bus;
use esp_soc::SocBus as _;
use esp32s3::{Machine, Stop, service::{attach, Profile}, timeline::Timeline};

const SYS: u32 = 0x600c0000;
const PC: u32 = 0x40380000;
const I: u32 = 0x42000000;
const D: u32 = 0x3c000000;
const EXT: u32 = 0x600c4000;
const MMU: u32 = EXT + 0x1000;
const J: &[u8] = &[6,255,255]; // j .
const LOAD: &[u8] = &[0x42,0x22,0,6,255,255]; // l32i a4,a2,0; j .

fn chip(code: &[u8]) -> Machine {
    let mut m = esp32s3::machine([0;6]);
    m.bus.enable_clocks(Default::default());
    for (addr,value) in [(SYS+0x60,0),(EXT,9),(EXT+0x60,9),(MMU,0)] {
        m.bus.write32(addr,value).unwrap();
    }
    m.bus.load_bytes(PC,code).unwrap();
    m.cores[0].pc = PC;
    m
}

fn install(m: &mut Machine,p: Profile) -> Result<esp32s3::approximate_timing::ApproximateCostModel,String> {
    let model = attach(m,p)?;
    for reg in [EXT+4,EXT+0x64] { m.bus.write32(reg,0).unwrap(); }
    Ok(model)
}

fn until(m: &mut Machine, ticks: u64) { Timeline::default().run_to(m,ticks).unwrap(); }

// At the reset frequency each CPU cycle takes six reference ticks.
// The first RSR after the pair reads the issue clock, including a
// one-cycle wait if the ADD immediately needs the SRAM load.
#[test]
fn load_then_consume() {
    for (issue, enabled, gap, add, wait) in [
        (1,false,false,4,0), (1,true,false,4,1), (1,true,true,4,0),
        (1,true,false,5,0), (2,true,false,4,0),
    ] {
        for split in [false,true] {
            let mut code = LOAD[..3].to_vec(); // l32i a4,a2,0
            if gap { code.extend([0x3d,0xf0]); } // nop.n
            // add.n a6,an,an; rsr.ccount a7; j .
            code.extend([add<<4|10,0x60|add,0x70,0xea,3,6,255,255]);
            let mut m = chip(&code);
            m.cores[0].set_ar(2,0x3fc89000);
            m.cores[0].set_ar(5,5);
            m.bus.write32(0x3fc89000,4).unwrap();
            let model = install(&mut m,Profile { issue, sram_load_use: enabled,
                ..Profile::payload_only() }).unwrap();
            let cycles = (2+u32::from(gap))*issue+wait;
            if split { until(&mut m,6); }
            until(&mut m,u64::from(cycles+issue)*6);
            assert_eq!(m.cores[0].get_ar(6),2*u32::from(add));
            assert_eq!(m.cores[0].get_ar(7),cycles,
                "Charge the adjacent SRAM dependency before issuing the following RSR");
            assert_eq!(model.stats().events[0],3+u64::from(gap));
            assert_eq!(model.stats().load_use_waits,[u64::from(wait),0]);
        }
    }
}

#[test]
fn interlock_is_local_to_each_core_and_internal_sram() {
    // l32i.n a4,a2,0; add.n a6,a4,a4; j .
    let mut m = chip(&[0x48,0x02,0x4a,0x64,6,255,255]);
    // l32i.n a5,a2,0; add.n a6,a5,a5; j .
    m.bus.load_bytes(0x40000400,&[0x58,0x02,0x5a,0x65,6,255,255]).unwrap();
    m.bus.write32(SYS,2).unwrap();
    let p = Profile { sram_load_use: true, ..Profile::payload_only() };
    let model = install(&mut m,p).unwrap();
    assert!(matches!(m.run_until(1,|_|true),Stop::Halted));
    for (c, core) in m.cores.iter_mut().enumerate() {
        core.set_ar(2,0x3fc89000 + c as u32 * 4);
    }
    until(&mut m,18);
    assert_eq!(model.stats().load_use_waits,[1,1]);
    assert_eq!(model.stats().events,[2,2]);

    for (base,next) in [(SYS,&[0x4a,0x64][..]), (D,&[0x4a,0x64]), (0x3fc89000,&[0x40,0xea,3])] {
        // The last pair overwrites a4 with RSR.CCOUNT, which does not read a4.
        let mut m = chip(&[&LOAD[..3],next,J].concat());
        m.cores[0].set_ar(2,base);
        let model = install(&mut m,p).unwrap();
        until(&mut m,252);
        assert!(model.stats().events[0] >= 2);
        assert_eq!(model.stats().load_use_waits,[0,0]);
    }
}

#[test]
fn throughput_control_and_exception_entry() {
    for (code,count) in [(&[0x3d,0xf0].repeat(12)[..],12),(J,4)] {
        let mut m = chip(code);
        let stats = install(&mut m,Profile::payload_only()).unwrap();
        until(&mut m,72);
        assert_eq!(stats.stats().events[0],count);
        assert_eq!(stats.stats().traps,0);
    }
    for irq in [false,true] {
        for trap in [2,9] {
            let mut m = chip(if irq { J } else { &[0,0,0] }); // ill
            let model = install(&mut m,Profile { trap, ..Profile::payload_only() }).unwrap();
            m.bus.load_bytes(PC+0x300,&[0x3d,0xf0]).unwrap();
            m.cores[0].vecbase = PC;
            if irq {
                m.bus.write32(0x60009018,0x1200).unwrap();
                m.bus.gpio_set_input(5,false);
                m.bus.write32(0x60004088,1<<13 | 3<<7).unwrap();
                m.bus.write32(0x600c2040,9).unwrap();
                m.cores[0].intenable = 1<<9;
                m.cores[0].ps = 1;
                m.bus.schedule_gpio(12,5,Some(true)).unwrap();
                until(&mut m,54);
                assert_eq!(model.stats().events[0],3);
                assert_eq!(model.stats().traps,0);
                assert_ne!(m.cores[0].interrupt & (1<<9),0);
            }
            m.cores[0].ps = 0;
            let entry = m.bus.cycles + 6*u64::from(trap);
            until(&mut m,entry);
            assert_eq!(model.stats().traps,1);
            assert_eq!(m.cores[0].pc,PC+0x300);
            assert_eq!(m.cores[0].exccause,if irq {4} else {0});
            assert_eq!(u64::from(m.cores[0].ccount),entry/6,
                "Charge the whole entry to CCOUNT, including an IRQ taken before the fetch");
            until(&mut m,entry+6);
            assert_eq!(m.cores[0].pc,PC+0x302);
        }
    }
}

#[test]
fn cold_line_boundary_warm_hit_and_cpu_rate_change() {
    for (offset,fills) in [(29,1),(30,2)] {
        let mut m = chip(J);
        m.bus.flash[offset..offset+3].copy_from_slice(J);
        m.cores[0].pc = I+offset as u32;
        let model = install(&mut m,Profile::payload_only()).unwrap();
        until(&mut m,24);
        assert_eq!(m.bus.observations().unwrap().fills,[0,fills]);
        m.bus.write32(SYS+0x60,3).unwrap(); // 10 MHz
        until(&mut m,192*fills);
        assert_eq!(model.stats().events[0],1);
        assert_eq!(u64::from(m.cores[0].ccount),4+(192*fills-24)/24);
        until(&mut m,192*fills+24);
        assert_eq!(m.bus.observations().unwrap().hits,[0,fills]);
        assert_eq!(model.stats().events[0],2);
    }
}

#[test]
fn cache_controls_and_physical_aliases() {
    for (reg,value) in [(0,0),(4,1),(0,5),(0,25)] {
        let mut m = chip(LOAD);
        m.cores[0].set_ar(2,D);
        install(&mut m,Profile::payload_only()).unwrap();
        m.bus.write32(EXT+reg,value).unwrap();
        assert!(matches!(Timeline::default().run_to(&mut m,6),Err(Stop::CostModel{..})));
    }
    for invalidate in [false,true] {
        let mut m = chip(&[LOAD[..3].to_vec(),LOAD.to_vec()].concat());
        m.cores[0].set_ar(2,D);
        m.bus.write32(MMU+4,0).unwrap();
        install(&mut m,Profile::payload_only()).unwrap();
        until(&mut m,192);
        assert_eq!(m.cores[0].pc,PC+3,"invalidate the line before the alias load issues");
        m.cores[0].set_ar(2,D+0x10000);
        if invalidate { m.bus.write32(EXT+0x28,1).unwrap(); }
        until(&mut m,204);
        let s = m.bus.observations().unwrap();
        assert_eq!((s.fills[0],s.hits[0]),if invalidate {(2,0)} else {(1,1)});
    }
}

#[test]
fn concurrent_loads_share_fills_and_serial_port() {
    for (page,expected,fills) in [(0,192,1),(1,384,2),(0x8000,240,2)] {
        let mut m = chip(LOAD);
        m.bus.write32(MMU+4,page).unwrap();
        m.bus.load_bytes(0x40000400,LOAD).unwrap();
        m.bus.write32(SYS,2).unwrap();
        let model = install(&mut m,Profile::payload_only()).unwrap();
        assert!(matches!(m.run_until(1,|_|true),Stop::Halted));
        m.cores[0].set_ar(2,D);
        m.cores[1].set_ar(2,D+0x10000);
        until(&mut m,12);
        let s = m.bus.observations().unwrap();
        assert_eq!(s.ready,[192,expected]);
        assert_eq!(s.fills,[fills,0]);
        until(&mut m,204);
        assert_eq!(model.stats().events,[2,if page == 0 {2} else {1}]);
    }
}

#[test]
fn warm_instruction_loop_runs_while_peer_waits_for_data() {
    let mut m = chip(J);
    m.bus.flash[..3].copy_from_slice(J);
    m.cores[0].pc = I;
    let model = install(&mut m,Profile::payload_only()).unwrap();
    until(&mut m,192);
    m.bus.load_bytes(0x40000400,LOAD).unwrap();
    m.bus.write32(SYS,2).unwrap();
    assert!(matches!(m.run_until(1,|_|true),Stop::Halted));
    m.cores[1].set_ar(2,D);
    until(&mut m,372);
    let stats = m.bus.observations().unwrap();
    assert_eq!(stats.hits,[0,10]);
    assert_eq!(stats.fills,[1,1]);
    assert_eq!(model.stats().events,[11,1]);
}

#[test]
fn psram_write_allocate_and_dirty_conflict_vary_with_line_size() {
    for (ctrl,ticks) in [(1,24),(9,48),(17,96)] {
        let mut m = chip(&[0x32,0x62,0].repeat(5)); // s32i a3,a2,0
        install(&mut m,Profile::payload_only()).unwrap();
        m.bus.write32(EXT,ctrl).unwrap();
        m.bus.write32(MMU,0x8000).unwrap();
        m.cores[0].set_ar(3,123);
        // Five dirty lines in the same set of the assumed four-way cache.
        for index in 0..5 {
            m.cores[0].set_ar(2,D+8192*index);
            let start = m.bus.cycles;
            until(&mut m,start+6);
            let s = m.bus.observations().unwrap();
            let evicted = u64::from(index == 4);
            assert_eq!(s.writebacks,evicted);
            assert_eq!(s.ready[0]-start,ticks*(1+evicted));
            until(&mut m,s.ready[0].next_multiple_of(6));
        }
    }
}

#[test]
fn reboot_drops_pending_service_and_restores_cache_port_defaults() {
    let mut m = chip(J);
    m.bus.flash[..3].copy_from_slice(J);
    m.cores[0].pc = I;
    install(&mut m,Profile::payload_only()).unwrap();
    until(&mut m,6);
    assert_eq!(m.bus.observations().unwrap().ready[0],192);
    m.reboot();
    assert_eq!(m.bus.observations().unwrap(),Default::default());
    for off in [4,0x64] { assert_eq!(m.bus.read32(EXT+off).unwrap() & 3,3); }
    assert_eq!(m.bus.read32(0x6003f060).unwrap() & 8,8);
    assert_eq!(m.bus.read32(SYS+0x1c).unwrap() & 64,0);
    assert_eq!(m.bus.read32(SYS+0x24).unwrap() & 64,64);
}

// tests/fixtures/{sram,opcode}-cost-receipt.json. The narrow evidence
// covers independent aligned loads, straight-line issue and direct jumps.
// Charging an 80 MHz DMA grant for every IRAM fetch would triple NOP cost.
#[test]
fn dma_prices_do_not_throttle_independent_lx7_issue_at_240_mhz() {
    for dma_ticks in [3,24] {
        for (code,count) in [(&[0x3d,0xf0].repeat(12)[..],12),(&LOAD[..3].repeat(12)[..],12),(J,4)] {
            let mut m = chip(code);
            m.bus.write32(SYS+0x60,1<<10).unwrap();
            m.bus.write32(SYS+0x10,2).unwrap();
            m.cores[0].set_ar(2,0x3fc90100);
            let mut profile = Profile::payload_only();
            profile.dma_sram.cycles_per_beat = dma_ticks;
            let model = install(&mut m,profile).unwrap();
            until(&mut m,12);
            assert_eq!(model.stats().events[0],count,"keep CPU SRAM issue independent of DMA beat prices");
            assert_eq!(model.stats().traps,0);
        }
    }
}

#[test]
fn interrupt_latches_during_cold_fetch_and_waits_for_issue() {
    let mut m = chip(J);
    m.bus.flash[..3].copy_from_slice(J);
    m.cores[0].pc = I;
    let model = install(&mut m,Profile::payload_only()).unwrap();
    m.bus.write32(0x60009018,0x1200).unwrap();
    m.bus.gpio_set_input(5,false);
    m.bus.write32(0x60004088,1<<13 | 3<<7).unwrap();
    m.bus.write32(0x600c2040,9).unwrap();
    m.cores[0].ps = 0;
    m.cores[0].vecbase = PC;
    m.cores[0].intenable = 1<<9;
    m.bus.schedule_gpio(20,5,Some(true)).unwrap();
    until(&mut m,24);
    assert_ne!(m.cores[0].interrupt & (1<<9),0);
    until(&mut m,192);
    assert_eq!(model.stats().traps,0);
    assert_eq!(m.cores[0].ccount,32);
    until(&mut m,210);
    assert_eq!(m.cores[0].pc,PC+0x300);
    assert_eq!(model.stats().traps,1);
}
