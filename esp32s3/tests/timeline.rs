//! Independent LX7 snippets. ESP-IDF 5.5.1 soc/esp32s3/register/soc/
//! {system,gpio,interrupt_core0,rtc_cntl}_reg.h. Durations below are literal
//! 240 MHz reference ticks. Instruction costs are deliberate test inputs.
use emu_core::{Bus, CostModel, ExecutionFacts, LifecycleFacts};
use esp32s3::{Machine, Stop, timeline::Timeline};
use esp_soc::SocBus as _;

const SYS: u32 = 0x600c_0000;
const RTC: u32 = 0x6000_8000;
const GPIO: u32 = 0x6000_4000;
const PC: u32 = 0x4038_0000;
const SPIN: &[u8] = &[6,255,255]; // j .

fn chip(code: &[u8]) -> Machine {
    let mut m = esp32s3::machine([0;6]);
    m.bus.enable_clocks(Default::default());
    m.bus.write32(SYS+0x60,0).unwrap(); // 40 MHz, six ticks per cycle
    m.bus.load_bytes(PC,code).unwrap();
    m.cores[0].pc = PC;
    m
}

struct Price([u32;2]);
impl CostModel for Price {
    fn lifecycle(&mut self, _: &LifecycleFacts) -> Result<(),String> { Ok(()) }
    fn cycles(&mut self, facts: &ExecutionFacts<'_>) -> Result<u32,String> { Ok(self.0[facts.core]) }
}

#[test]
fn independent_core_debt_survives_pause_dfs_and_sleep() {
    let mut m = chip(SPIN);
    m.bus.load_bytes(0x4000_0400,SPIN).unwrap();
    m.bus.write32(SYS,2).unwrap();
    m.set_cost_model(Box::new(Price([4,7]))).unwrap();
    let mut t = Timeline::default();
    assert!(matches!(m.run_until(20,|b| b.cpu_cycles() >= 4), Stop::Halted));
    assert_eq!((m.bus.cycles,m.cores[0].insn_count,m.cores[1].insn_count),(24,1,1));
    m.bus.write32(SYS+0x60,3).unwrap(); // 10 MHz
    t.run_to(&mut m,48).unwrap();
    assert_eq!(m.bus.cpu_cycles(),5);
    m.bus.write32(RTC+0x2c,0).unwrap();
    m.bus.write32(RTC+0x3c,8<<15).unwrap();
    m.bus.write32(RTC+4,136).unwrap(); // 1 ms after reset, including active time
    m.bus.write32(RTC+8,1<<16).unwrap();
    m.bus.write32(RTC+0x18,1<<31).unwrap();
    t.run_to(&mut m,240_000).unwrap();
    assert_eq!((t.timer,m.bus.cpu_cycles()),(1,5));
    t.run_to(&mut m,240_048).unwrap(); // core 1 ready, no new issue yet
    assert_eq!((m.cores[0].insn_count,m.cores[1].insn_count),(2,1));
    t.run_to(&mut m,240_072).unwrap();
    assert_eq!((m.cores[0].insn_count,m.cores[1].insn_count),(2,2));
    t.run_to(&mut m,240_096).unwrap();
    assert_eq!((m.cores[0].insn_count,m.cores[1].insn_count),(3,2));
}

fn input(m: &mut Machine) {
    m.bus.write32(0x60009018,0x1200).unwrap();
    m.bus.gpio_set_input(5,false);
    m.bus.write32(GPIO+0x88,1<<13 | 3<<7).unwrap(); // any edge
    m.bus.write32(0x600c_2040,9).unwrap();
    m.bus.observe_gpio(true);
}

#[test]
fn pin_history_latch_and_lx7_reads_are_distinct() {
    // Four l32i a4..a7,a2,0. Each read issues 12 ticks apart.
    let code = [0x42,0x22,0,0x52,0x22,0,0x62,0x22,0,0x72,0x22,0];
    for mode in [0,1,64] {
        for phase in 1..=12 {
            let mut m = chip(&code);
            let mut t = if mode == 0 {
                m.set_cost_model(Box::new(Price([2,2]))).unwrap();
                Timeline::default()
            } else { Timeline::batched(&mut m,2,mode).unwrap() };
            input(&mut m);
            m.cores[0].set_ar(2,GPIO+0x3c);
            // Reverse enqueue order. Both edges fit inside one ordinary batch.
            m.bus.schedule_gpio(phase+5,5,Some(false)).unwrap();
            m.bus.schedule_gpio(phase,5,Some(true)).unwrap();
            if mode == 1 { for at in [6,18,30] { t.run_to(&mut m,at).unwrap(); } }
            t.run_to(&mut m,48).unwrap();
            assert_eq!(m.bus.take_gpio_events(),[(phase,5,true),(phase+5,5,false)]);
            assert!(!m.bus.periph.gpio.level(5));
            assert_eq!(m.bus.read32(GPIO+0x44).unwrap() & 32,32);
            assert_ne!(m.cores[0].ext_irq_lines & (1<<9),0);
            for i in 0..4 {
                assert_eq!(m.cores[0].get_ar(4+i) & 32 != 0,i==1 && phase>=8,"mode {mode} phase {phase} read {i}");
            }
        }
    }
}

#[test]
fn sleep_rechecks_levels_at_the_minimum_and_alarm() {
    for single_tick in [false,true] {
        for (rise,fall,wake,cause) in [(10,100,240_000,8),(10,200_000,120_000,4),
            (10,120_000,240_000,8),(145_001,150_000,145_001,4),(240_000,240_001,240_000,12)] {
            let mut m = chip(SPIN);
            let mut t = Timeline::batched(&mut m,2,64).unwrap();
            t.single_tick = single_tick;
            input(&mut m);
            m.bus.write32(GPIO+0x88,1<<10 | 5<<7).unwrap();
            m.bus.write32(RTC+0x2c,68<<8).unwrap(); // 0.5 ms minimum
            m.bus.write32(RTC+0x3c,12<<15).unwrap();
            m.bus.write32(RTC+4,136).unwrap();
            m.bus.write32(RTC+8,1<<16).unwrap();
            m.bus.write32(RTC+0x18,1<<31).unwrap();
            m.bus.schedule_gpio(rise,5,Some(true)).unwrap();
            m.bus.schedule_gpio(fall,5,Some(false)).unwrap();
            t.run_to(&mut m,wake-1).unwrap();
            assert!(m.bus.periph.rtc.light_sleep_requested());
            t.run_to(&mut m,wake).unwrap();
            assert_eq!(m.bus.read32(RTC+0x130).unwrap(),cause);
            assert_eq!((m.bus.cpu_cycles(),m.cores[0].insn_count),(0,0));
            assert_eq!(m.bus.cycles,wake);
        }
    }
}

#[test]
fn scheduled_drive_and_release_survive_reset() {
    let mut m = chip(SPIN);
    m.bus.write32(0x60009018,0x1200).unwrap();
    assert!(m.bus.schedule_gpio(12,64,Some(true)).is_err());
    m.bus.schedule_gpio(6,5,Some(true)).unwrap();
    m.bus.schedule_gpio(16,5,None).unwrap();
    m.bus.tick(1);
    assert!(m.bus.periph.gpio.level(5));
    assert!(m.bus.schedule_gpio(5,5,None).is_err());
    m.reboot();
    m.bus.write32(0x60009018,0x1280).unwrap();
    assert!(m.bus.periph.gpio.level(5));
    m.bus.observe_gpio(true);
    m.bus.tick(1); // reset clock is 20 MHz. The release is inside this CPU cycle.
    assert_eq!(m.bus.take_gpio_events(),[(16,5,false)]);
    assert_eq!(m.bus.cpu_cycles(),2);
}

#[test]
fn timeline_requires_independent_core_timing() {
    let mut m = chip(SPIN);
    let mut t = Timeline::default();
    for attempt in 0..2 {
        if attempt == 1 { m.set_approximate_jit_timing(2,64).unwrap(); }
        assert!(matches!(t.run_to(&mut m,60),Err(Stop::CostModelLifecycle { reason,.. }) if reason.contains("Timeline::batched")));
        assert_eq!(m.bus.cycles,0);
    }
}

#[test]
fn waiti_stops_at_the_first_cpu_edge_after_the_pulse() {
    for quantum in [1,64] {
        let mut m = chip(&[0,0x70,0,6,255,255]); // waiti 0, j .
        let mut t = Timeline::batched(&mut m,1,quantum).unwrap();
        input(&mut m);
        m.cores[0].ps = 0;
        m.cores[0].intenable = 1<<9;
        m.bus.schedule_gpio(101,5,Some(true)).unwrap();
        m.bus.schedule_gpio(102,5,Some(false)).unwrap();
        assert!(matches!(m.run_until(32,|b| b.periph.gpio.irq()),Stop::Halted));
        assert_eq!((m.bus.cycles,m.cores[0].ccount),(102,17));
        assert_eq!(m.cores[0].insn_count,1);
        assert!(!m.bus.periph.gpio.level(5));
        assert_ne!(m.cores[0].interrupt & (1<<9),0);
        t.run_to(&mut m,108).unwrap();
        assert!(!m.cores[0].waiting);
        assert_eq!(m.cores[0].ccount,18,"Charge the interrupt slot while waking from WAITI");
    }
}

// A NOP retires. A following load to a4 faults on the occupied
// adjacent window before it can read memory. Both slots consume time.
#[test]
fn clock_tracks_pre_execution_window_trap() {
    for mode in [0,1,64] {
        let mut m = chip(&[0x3d,0xf0,0x42,0x22,0]); // nop.n; l32i a4,a2,0
        let mut t = if mode == 0 {
            m.set_cost_model(Box::new(Price([3,3]))).unwrap();
            Timeline::default()
        } else { Timeline::batched(&mut m,3,mode).unwrap() };
        let cpu = &mut m.cores[0];
        cpu.ps = xtensa_lx7::state::ps::WOE;
        cpu.windowbase = 0;
        cpu.windowstart = 7;
        cpu.vecbase = PC+0x1000;
        cpu.ccount = u32::MAX-4;
        t.run_to(&mut m,36).unwrap();
        let cpu = &m.cores[0];
        assert_eq!((cpu.pc,cpu.epc[1],cpu.insn_count),(PC+0x1000,PC+2,1));
        assert_eq!(cpu.ccount,1,"Charge the pre-execution trap exactly once across wrap (mode {mode})");
    }
}

#[test]
fn guest_sleep_store_stops_before_following_load() {
    for mode in [0,1,64] {
        // s32i a3,a2,0; l32i a4,a2,0. No host request to enter sleep.
        let mut m = chip(&[0x32,0x62,0,0x42,0x22,0,6,255,255]);
        let mut t = if mode == 0 {
            m.set_cost_model(Box::new(Price([3,3]))).unwrap();
            Timeline::default()
        } else { Timeline::batched(&mut m,3,mode).unwrap() };
        m.cores[0].set_ar(2,RTC+0x18);
        m.cores[0].set_ar(3,1<<31);
        m.cores[0].set_ar(4,0xffff_ffff);
        m.bus.write32(RTC+0x2c,0).unwrap();
        m.bus.write32(RTC+0x3c,8<<15).unwrap();
        m.bus.write32(RTC+4,136).unwrap();
        m.bus.write32(RTC+8,1<<16).unwrap();
        t.run_to(&mut m,120_000).unwrap();
        assert!(m.bus.periph.rtc.light_sleep_requested());
        assert_eq!(m.cores[0].insn_count,1);
        assert_eq!(m.bus.cpu_cycles(),0);
        t.run_to(&mut m,240_018).unwrap();
        assert_eq!(m.cores[0].get_ar(4),0xffff_ffff);
        assert_eq!((m.bus.cpu_cycles(),t.timer),(3,1));
        t.run_to(&mut m,240_024).unwrap();
        assert_eq!(m.cores[0].get_ar(4) >> 31,0);
    }
}

#[test]
fn a_busy_peer_can_publish_between_two_instructions() {
    const WORD: u32 = 0x3fc8_9000;
    for mode in [0,1,64] {
        for split in [false,true] {
            // At issue 0 core 0 does nop.n and core 1 stores. At 1 core 0 loads.
            let mut m = chip(&[0x3d,0xf0,0x42,0x22,0,6,255,255]);
            m.bus.load_bytes(0x4000_0400,&[0x32,0x62,0,6,255,255]).unwrap();
            m.bus.write32(WORD,0).unwrap();
            m.bus.write32(SYS,2).unwrap();
            let mut t = if mode == 0 {
                m.set_cost_model(Box::new(Price([1,1]))).unwrap();
                Timeline::default()
            } else { Timeline::batched(&mut m,1,mode).unwrap() };
            assert!(matches!(m.run_until(1,|_| true),Stop::Halted)); // release APP before seeding ARs
            m.cores[0].set_ar(2,WORD);
            m.cores[1].set_ar(2,WORD);
            m.cores[1].set_ar(3,123);
            if split { t.run_to(&mut m,6).unwrap(); }
            t.run_to(&mut m,12).unwrap();
            assert_eq!(m.bus.read32(WORD).unwrap(),123);
            assert_eq!(m.cores[0].get_ar(4),123,"mode {mode} split {split}: stop at the peer's issue boundary");
        }
    }
}

#[test]
fn timer_and_gpio_reach_separate_lines_on_the_same_boundary() {
    // IDF 5.5.1 timer_group_reg.h and soc/interrupts.h TG0_T0_LEVEL (50).
    const TG: u32 = 0x6001_f000;
    for quantum in [1,64] {
        for split in [false,true] {
            let mut m = chip(SPIN);
            let mut t = Timeline::batched(&mut m,3,quantum).unwrap();
            input(&mut m);
            m.bus.write32(0x600c_2000+50*4,5).unwrap();
            m.bus.write32(TG+0x10,16).unwrap();
            m.bus.write32(TG+0x70,1).unwrap();
            m.bus.write32(TG,0xc000_4400).unwrap(); // APB/2, alarm at 16
            m.bus.schedule_gpio(192,5,Some(true)).unwrap();
            if split {
                t.run_to(&mut m,186).unwrap();
                assert_eq!(m.cores[0].ext_irq_lines & 0x220,0);
            }
            t.run_to(&mut m,192).unwrap();
            assert_eq!(m.cores[0].ext_irq_lines & 0x220,0x220);
            assert_eq!(m.cores[0].insn_count,11); // starts at 0,3,...,30
            m.bus.write32(TG+0x7c,1).unwrap();
            t.run_to(&mut m,198).unwrap();
            assert_eq!(m.cores[0].ext_irq_lines & 0x220,0x200);
            assert_eq!(m.cores[0].insn_count,11);
        }
    }
}

#[test]
fn fractional_cpu_phase_survives_host_boundaries() {
    for split in [false,true] {
        let mut m = chip(SPIN);
        m.bus.write32(SYS+0x10,1).unwrap();
        m.bus.write32(SYS+0x60,1024).unwrap(); // 160 MHz, two edges per three ticks
        let mut t = Timeline::batched(&mut m,3,64).unwrap();
        input(&mut m);
        m.bus.schedule_gpio(2,5,Some(true)).unwrap();
        if split {
            t.run_to(&mut m,1).unwrap();
            assert_eq!(m.bus.cycles,1);
            t.run_to(&mut m,2).unwrap();
            assert_eq!(m.bus.cycles,3);
        }
        t.run_to(&mut m,240).unwrap();
        assert_eq!(m.bus.take_gpio_events(),[(2,5,true)]);
        assert_eq!((m.bus.cycles,m.bus.cpu_cycles(),m.cores[0].insn_count),(240,160,54));
    }
}

#[test]
fn stopped_digital_counter_does_not_replay_sleep_edges() {
    // IDF 5.5.1 S3 gpio_sig_map.h PCNT_SIG_CH0_IN0_IDX and pcnt_reg.h U0.
    const PCNT: u32 = 0x6001_7000;
    for single_tick in [false,true] {
        let mut m = chip(SPIN);
        let mut t = Timeline::batched(&mut m,1,64).unwrap();
        t.single_tick = single_tick;
        input(&mut m);
        m.bus.write32(GPIO+0x154+4*33,0x80+5).unwrap();
        let gates = m.bus.read32(SYS+0x18).unwrap();
        m.bus.write32(SYS+0x18,gates|1024).unwrap();
        m.bus.write32(PCNT+0x60,0).unwrap();
        m.bus.write32(PCNT,1<<18).unwrap(); // increment on rising edge
        for at in [120,240_120] {
            m.bus.schedule_gpio(at,5,Some(true)).unwrap();
            m.bus.schedule_gpio(if at==120 { 240_090 } else { at+60 },5,Some(false)).unwrap();
        }
        m.bus.write32(RTC+0x2c,0).unwrap();
        m.bus.write32(RTC+0x3c,8<<15).unwrap();
        m.bus.write32(RTC+4,136).unwrap();
        m.bus.write32(RTC+8,1<<16).unwrap();
        m.bus.write32(RTC+0x18,1<<31).unwrap();
        t.run_to(&mut m,240_060).unwrap();
        assert_eq!(m.bus.read32(PCNT+0x30).unwrap(),0,"discard digital edge work while its clock is stopped");
        t.run_to(&mut m,240_240).unwrap();
        assert_eq!(m.bus.read32(PCNT+0x30).unwrap(),1);
        assert_eq!(m.bus.take_gpio_events().len(),4);
    }
}
