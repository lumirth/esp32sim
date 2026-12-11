//! S3 TRM v1.8 ch. 7,10,11. ESP-IDF 5.5.1 {system,rtc_cntl,timer_group}_reg.h.
//! Inputs and expected values below are literal external durations, independent of the clock implementation.
use emu_core::Bus as _;
use esp32s3::{bus::SocBus, clocks::Oscillators, Stop};
const RTC: u32 = 0x6000_8000;
const TG: u32 = 0x6001_f000;
const SYS: u32 = 0x600c_0000;
fn chip() -> SocBus {
    let mut b = SocBus::new(8192,0,[0;6]);
    b.enable_clocks(Oscillators::default());
    assert_eq!(b.periph.frequencies(), (20_000_000,20_000_000)); // reset PRE_DIV_CNT is one
    b.write32(SYS+0x60,0).unwrap(); // undivided 40 MHz crystal
    b
}
fn run(b: &mut SocBus, cycles: u32) { b.tick(cycles); b.flush_ticks(); }
fn latch(b: &mut SocBus) -> u32 {
    b.write32(RTC + 12, 1 << 31).unwrap();
    b.read32(RTC + 16).unwrap()
}

#[test]
fn mux_and_calibration_have_independent_selectors() {
    for (osc, mux, select, edges, crystals) in [
        (Oscillators::default(), 0, 0, 136_000, 200_000), // 680 * 40 MHz / 136 kHz
        (Oscillators::default(), 2, 1, 68_359, 397_897),
        (Oscillators { rc_fast: 16_000_000, ..Default::default() }, 2, 1, 62_500, 435_200),
        (Oscillators { xtal32k: 32768, ..Default::default() }, 1, 2, 32_768, 830_078)
    ] {
        let mut b = chip();
        b.enable_clocks(osc);
        b.write32(RTC+0x74, mux<<30 | 0x300).unwrap();
        run(&mut b, 40_000_000);
        assert_eq!(latch(&mut b), edges);
        b.write32(TG+0x68, 1<<31 | 680<<16 | select<<13).unwrap();
        run(&mut b, crystals-1);
        assert_eq!(b.read32(TG+0x68).unwrap() & 0x8000, 0);
        run(&mut b, 1);
        assert_ne!(b.read32(TG+0x68).unwrap() & 0x8000, 0);
        assert_eq!(b.read32(TG+0x6c).unwrap()>>7, crystals);
    }
}

#[test]
fn no_crystal_and_gated_divider_time_out() {
    for (cfg, source) in [(0x100,2), (0x280,1), (0,1)] {
        let mut b = chip();
        b.write32(RTC+0x74,cfg).unwrap();
        b.write32(TG+0x80,1024<<7).unwrap();
        b.write32(TG+0x68,1<<31 | 1<<16 | source<<13).unwrap();
        run(&mut b,1023);
        assert_eq!(b.read32(TG+0x80).unwrap() & 1,0);
        run(&mut b,1);
        assert_eq!(b.read32(TG+0x80).unwrap() & 1,1);
        assert_eq!(b.read32(TG+0x68).unwrap() & 0x8000,0);
    }
}

#[test]
fn xtensa_program_switches_cpu_and_timer_domains() {
    // xtensa-esp32s3-elf-as, .begin no-transform: s32i a3,a2,0; memw; l32i a4,a2,0; rsr.ccount a5; j .
    let mut m = esp32s3::machine([0;6]);
    m.bus.enable_clocks(Default::default());
    m.quantum = 1;
    m.bus.load_bytes(0x40380000,&[0x32,0x62,0,0xc0,0x20,0,0x42,0x22,0,0x50,0xea,3,6,255,255]).unwrap();
    for (reg, value, expected) in [(0x60,3,10),(0x60,0,40),(0x10,0,40),(0x60,1024,80),(0x10,1,160),(0x10,2,240)] {
        m.cores[0].pc = 0x40380000;
        m.cores[0].set_ar(2,SYS+reg);
        m.cores[0].set_ar(3,value);
        assert!(matches!(m.run(4),Stop::MaxInsns));
        assert_eq!(m.cores[0].get_ar(4),value);
        assert_eq!(m.bus.periph.frequencies(), (expected*1_000_000,expected.min(80)*1_000_000));
        let start = m.bus.cycles;
        let cc = m.cores[0].ccount;
        assert!(matches!(m.run(expected),Stop::MaxInsns));
        assert_eq!(m.cores[0].ccount-cc,expected as u32);
        assert_eq!(m.bus.cycles-start,240);
    }
}

#[test]
fn timer_prescaler_tracks_apb_or_crystal_across_switch() {
    let mut b = chip();
    for (offset, src) in [(0,0),(0x24,1<<9)] {
        b.write32(TG+offset,0xc000_0000 | 2<<13 | src).unwrap();
    }
    run(&mut b,40);
    b.write32(SYS+0x60,3).unwrap();
    run(&mut b,10);
    assert_eq!(b.periph.timg[0].t[0].count,25);
    assert_eq!(b.periph.timg[0].t[1].count,40);
    assert_eq!(b.cycles,480);
}

#[test]
fn sleep_retains_phase_and_minimum_in_both_modes() {
    for single in [true,false] {
        for (alarm, expected) in [(254,895269),(255,895269),(256,898780)] {
            let mut b = chip();
            b.write32(RTC+0x74,2<<30).unwrap();
            run(&mut b, 111);
            b.write32(RTC+0x2c,255<<8).unwrap();
            b.write32(RTC+0x3c,8<<15).unwrap();
            b.write32(RTC+4,alarm).unwrap();
            b.write32(RTC+8,1<<16).unwrap();
            b.write32(RTC+0x18,1<<31).unwrap();
            for _ in 0..257 { if b.advance_light_sleep(1_000_000,single) == 8 { break; } }
            assert!(!b.periph.rtc.light_sleep_requested());
            assert_eq!(b.cycles,expected);
        }
    }
}

#[test]
fn watchdog_pause_is_a_register_choice() {
    for pause in [false,true] {
        let mut b = chip();
        b.periph.rtc.ram.write(0x98, 0xc0000000 | u32::from(pause)<<9);
        b.periph.rtc.ram.write(0x9c,68); // default eFuse doubles this to 136 edges
        run(&mut b,39_999);
        assert!(!b.periph.rtc.sw_reset);
        b.write32(RTC+0x18,1<<31).unwrap();
        b.advance_light_sleep(240_000,false);
        assert_eq!(b.periph.rtc.sw_reset,!pause);
    }
}

#[test]
fn gpio_wake_requires_the_selected_level_and_minimum() {
    use esp_soc::SocBus as _;
    for active in [true,false] {
        let mut b = chip();
        b.gpio_set_input(11,!active);
        b.write32(0x60004074+4*11,1<<10 | (4+u32::from(active))<<7).unwrap();
        b.write32(RTC+0x2c,136<<8).unwrap();
        b.write32(RTC+0x3c,4<<15).unwrap();
        b.write32(RTC+0x18,1<<31).unwrap();
        assert_eq!(b.advance_light_sleep(120000,false),0);
        b.gpio_set_input(11,active);
        assert_eq!(b.advance_light_sleep(239999,false),0);
        assert_eq!(b.advance_light_sleep(480000,false),4);
        assert_eq!(b.cycles,240000);
    }
}

#[test]
fn cache_and_shared_bus_deadline_sensitivity() {
    use esp32s3::approximate_cache::CacheConfig;
    for fill in [64,128] {
        for shared in [false,true] {
            let mut b = SocBus::new(65536,65536,[0;6]);
            b.enable_clocks(Default::default());
            b.write32(SYS+0x60,1<<10).unwrap();
            b.enable_approximate_cache(CacheConfig { line_bytes:32,fill_cycles:fill,..Default::default() });
            b.set_approximate_cache_contention(shared);
            b.write32(0x600c5000,0).unwrap();
            b.write32(0x600c5004,1<<15).unwrap();
            b.begin_timing_batch(0,0);
            b.read32(0x3c000000).unwrap();
            assert_eq!(b.take_timing_penalty(),fill);
            b.read32(0x3c00001c).unwrap();
            assert_eq!(b.take_timing_penalty(),0);
            b.begin_timing_batch(1,0);
            b.read32(0x3c010000).unwrap();
            let cost = b.take_timing_penalty();
            assert_eq!(cost,if shared { 2*fill } else { fill });
            // A one-microsecond budget at 80 MHz survives only the optimistic combination.
            assert_eq!(cost<=80, !shared && fill==64);
        }
    }
}

#[test]
fn two_cores_share_wall_time_but_not_ccount() {
    for second in [false,true] {
        for cpi in [1,2] {
            let mut m = esp32s3::machine([0;6]);
            m.bus.enable_clocks(Default::default());
            m.bus.write32(SYS+0x60,1<<10).unwrap();
            m.quantum = 1;
            for pc in [0x40380000,0x40000400] { m.bus.load_bytes(pc,&[6,255,255]).unwrap(); }
            m.cores[0].pc = 0x40380000;
            m.bus.write32(SYS,u32::from(second)<<1).unwrap();
            m.set_approximate_jit_timing(cpi,1).unwrap();
            assert!(matches!(m.run(64), Stop::MaxInsns));
            for (i,core) in m.cores.iter().enumerate() {
                let n = if second || i == 0 { 64 } else { 0 };
                assert_eq!(core.insn_count,n);
                assert_eq!(core.ccount,n as u32*cpi);
            }
            assert_eq!(m.bus.cycles,64*3*u64::from(cpi));
            assert_eq!(m.bus.cycles<=240,cpi==1);
        }
    }
}
