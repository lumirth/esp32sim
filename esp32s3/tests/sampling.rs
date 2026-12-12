//! S3 TRM v1.8 §§6.4 and 38. ESP-IDF v5.5.1 gpio_reg.h, io_mux_reg.h,
//! gpio_sig_map.h, system_reg.h and pcnt_reg.h. One tick = 1/240 MHz.
use emu_core::Bus as _;
use esp_soc::SocBus as _;
use esp32s3::{Machine,timeline::Timeline};
const SYS:u32 = 0x600c0000;
const GPIO:u32 = 0x60004000;
const G5:u32 = 0x60009018;
const PCNT:u32 = 0x60017000;

fn chip() -> Machine {
    let mut m = esp32s3::machine([0;6]);
    m.bus.enable_clocks(Default::default());
    m.bus.write32(SYS+0x60,0).unwrap();
    m.bus.gpio_set_input(5,false);
    m.bus.write32(G5,0x1200).unwrap();
    m.bus.load_bytes(0x40380000,&[6,255,255]).unwrap();
    m.cores[0].pc = 0x40380000;
    m
}
fn tick(m:&mut Machine,n:u32) { m.bus.tick(n); m.bus.flush_ticks(); }
fn pin(m:&mut Machine) -> bool { m.bus.read32(GPIO+0x3c).unwrap()&32!=0 }

#[test]
fn both_stage_selectors_and_bypass() {
    for (a,b,at) in [(0,0,1),(1,0,3),(2,0,6),(3,0,6),(0,1,3),(2,1,9),(1,2,6),(2,2,12),(3,3,12),(1,1,9)] {
        let mut m = chip();
        m.bus.write32(GPIO+0x88,a<<3|b|1<<7).unwrap();
        m.bus.schedule_gpio(1,5,Some(true)).unwrap();
        // Host sees the raw wire. Each APB edge rounds only at the final reference tick.
        tick(&mut m,1);
        assert_eq!(pin(&mut m),at<=6,"{a}/{b}");
        assert_eq!(m.bus.read32(GPIO+0x44).unwrap()&32,if at<=6 {32} else {0});
        tick(&mut m,1);
        assert!(pin(&mut m));
    }
}
#[test]
fn filter_phase_and_irq_history() {
    for (start,width) in [(1,12),(1,13),(1,17),(1,18),(4,16),(5,14),(6,13),(6,19)] {
        for split in [false,true] {
            let mut m = chip();
            m.bus.write32(G5,0x9200).unwrap();
            m.bus.write32(GPIO+0x88,1<<7|1<<13).unwrap();
            m.bus.schedule_gpio(start,5,Some(true)).unwrap();
            m.bus.schedule_gpio(start+width,5,Some(false)).unwrap();
            if split { for _ in 0..10 { tick(&mut m,1); } } else { tick(&mut m,10); }
            let samples = (start+width)/6-start/6;
            assert_eq!(m.bus.periph.gpio.irq(),samples>=3,"{start}/{width}");
            assert!(!pin(&mut m));
        }
    }
}
#[test]
fn divider_change_and_stopped_clock() {
    let mut m = chip();
    m.bus.write32(G5,0x9200).unwrap();
    m.bus.schedule_gpio(1,5,Some(true)).unwrap();
    tick(&mut m,2);
    assert!(!pin(&mut m));
    m.bus.write32(SYS+0x60,3).unwrap();
    tick(&mut m,1);
    assert_eq!(m.bus.cycles,36);
    assert!(pin(&mut m));
    m.bus.write32(G5,0x9000).unwrap();
    assert!(!pin(&mut m),"FUN_IE gates the input");
    m.bus.write32(G5,0x1200).unwrap();
    assert!(pin(&mut m));
}
#[test]
fn host_stops_cannot_skip_a_filtered_irq() {
    for quantum in [1,64] {
        let mut m = chip();
        let mut t = Timeline::batched(&mut m,1,quantum).unwrap();
        m.bus.write32(G5,0x9200).unwrap();
        m.bus.write32(GPIO+0x88,2<<3|2|1<<7|1<<13).unwrap();
        m.bus.schedule_gpio(1,5,Some(true)).unwrap();
        m.bus.schedule_gpio(25,5,Some(false)).unwrap();
        t.run_to(&mut m,24).unwrap();
        assert!(!pin(&mut m));
        t.run_to(&mut m,30).unwrap();
        assert!(pin(&mut m));
        t.run_to(&mut m,80).unwrap();
        assert!(!pin(&mut m));
        assert!(m.bus.periph.gpio.irq());
    }
}

fn counter(m:&mut Machine,signal:u32,sel:u32) {
    m.bus.write32(GPIO+0x154+signal*4,0x80|sel).unwrap();
}
fn start(m:&mut Machine) {
    let gates = m.bus.read32(SYS+0x18).unwrap();
    m.bus.write32(SYS+0x18,gates|1024).unwrap();
    m.bus.write32(PCNT+0x60,0).unwrap();
}
#[test]
fn different_units_qualify_the_same_wire_independently() {
    let mut m = chip();
    assert_eq!(m.bus.read32(PCNT).unwrap(),0x3c10);
    assert_eq!(m.bus.read32(PCNT+0x60).unwrap(),0x55);
    for (unit,n) in [(0,2),(1,4)] {
        counter(&mut m,33+unit*4,5);
        m.bus.write32(PCNT+unit*12,1<<18|1024|n).unwrap();
    }
    start(&mut m);
    for (t,high) in [(1,true),(19,false),(43,true),(77,false)] {
        m.bus.schedule_gpio(t,5,Some(high)).unwrap();
    }
    tick(&mut m,2);
    assert_eq!(m.bus.read32(PCNT+0x30).unwrap(),0);
    tick(&mut m,1);
    assert_eq!(m.bus.read32(PCNT+0x30).unwrap(),1);
    tick(&mut m,16);
    assert_eq!(m.bus.read32(PCNT+0x30).unwrap(),2);
    assert_eq!(m.bus.read32(PCNT+0x34).unwrap(),1);
}
#[test]
fn polarity_control_filter_and_gate() {
    let mut m = chip();
    m.bus.write32(G5+4,0x1200).unwrap();
    m.bus.gpio_set_input(6,false);
    counter(&mut m,33,5|64);
    counter(&mut m,37,5);
    counter(&mut m,39,6);
    m.bus.write32(PCNT,1<<18).unwrap();
    m.bus.write32(PCNT+12,1<<18|1<<20|1024|3).unwrap();
    start(&mut m);
    for (t,pin,v) in [(1,5,true),(7,6,true),(14,6,false),(25,5,false)] {
        m.bus.schedule_gpio(t,pin,Some(v)).unwrap();
    }
    tick(&mut m,4);
    assert_eq!(m.bus.read32(PCNT+0x30).unwrap(),0);
    assert_eq!(m.bus.read32(PCNT+0x34).unwrap(),1,"brief control glitch cannot invert the count");
    tick(&mut m,1);
    assert_eq!(m.bus.read32(PCNT+0x30).unwrap(),1);
    m.bus.write32(SYS+0x18,0).unwrap();
    m.bus.schedule_gpio(31,5,Some(true)).unwrap();
    tick(&mut m,10);
    assert_eq!(m.bus.read32(PCNT+0x34).unwrap(),1);
    m.bus.write32(SYS+0x20,1024).unwrap();
    assert_eq!(m.bus.read32(PCNT+0x34).unwrap(),0);
}

#[test]
fn pulse_width_in_periods_not_sample_points() {
    for start_tick in 1..=6 {
        for width in 17..=19 {
            let mut m = chip();
            counter(&mut m,33,5);
            m.bus.write32(PCNT,1<<18|1024|3).unwrap();
            start(&mut m);
            m.bus.schedule_gpio(start_tick,5,Some(true)).unwrap();
            m.bus.schedule_gpio(start_tick+width,5,Some(false)).unwrap();
            tick(&mut m,2);
            let gates = m.bus.read32(SYS+0x18).unwrap();
            m.bus.write32(SYS+0x18,gates^4).unwrap();
            m.bus.write32(PCNT+0x60,8).unwrap(); // pause unit 1 only
            tick(&mut m,6);
            assert_eq!(m.bus.read32(PCNT+0x30).unwrap(),u32::from(width>=18),"{start_tick}/{width}");
        }
    }
}
#[test]
fn count_partial_periods_across_dfs() {
    for end in [39,40] {
        let mut m = chip();
        counter(&mut m,33,5);
        m.bus.write32(PCNT,1<<18|1024|3).unwrap();
        start(&mut m);
        m.bus.schedule_gpio(1,5,Some(true)).unwrap();
        m.bus.schedule_gpio(end,5,Some(false)).unwrap();
        tick(&mut m,2); // 11/6 periods at 40 MHz, remaining 7/6 cost 28 ticks at 10 MHz
        m.bus.write32(SYS+0x60,3).unwrap();
        tick(&mut m,3);
        assert_eq!(m.bus.read32(PCNT+0x30).unwrap(),u32::from(end==40));
    }
}

#[test]
fn raw_release_is_observable_even_when_filtered_out() {
    let mut m = chip();
    m.bus.write32(G5,0x9280).unwrap(); // pull-down
    m.bus.observe_gpio(true);
    m.bus.schedule_gpio(1,5,Some(true)).unwrap();
    m.bus.schedule_gpio(9,5,None).unwrap();
    tick(&mut m,6);
    assert!(!pin(&mut m));
    assert_eq!(m.bus.take_gpio_events(),[(1,5,true),(9,5,false)]);
}

#[test]
fn sub_cycle_phase_at_240_mhz() {
    for (a,b,at) in [(0,0,1),(1,0,2),(2,0,3),(2,1,5),(2,2,6),(1,1,5)] {
        let mut m = chip();
        m.bus.write32(SYS+0x10,2).unwrap();
        m.bus.write32(SYS+0x60,1024).unwrap();
        m.bus.write32(GPIO+0x88,a<<3|b).unwrap();
        m.bus.schedule_gpio(1,5,Some(true)).unwrap();
        for t in 1..=7 {
            tick(&mut m,1);
            assert_eq!(m.bus.cycles,t);
            assert_eq!(pin(&mut m),t>=at,"{a}/{b}, tick {t}");
        }
    }
}

#[test]
fn same_k150_current_pulse_can_fail_at_three_different_boundaries() {
    use esp32s3::board::k150::{machine,Pad};
    // I/C at 33 uA into 2 pF crosses 1.65 V at 100 ns (tick 24).
    // Reverse at 150 ns. The digital high spans ticks 24..48. With
    // another 2 pF the peak is only 1.2375 V and there is no crossing.
    for (load,divider,mux,threshold,wire,irq,count) in [
        (0.,0,0x9200,3,true,true,1),
        (2.,0,0x9200,3,false,false,0),
        (0.,3,0x9200,3,true,false,0),
        (0.,0,0x9200,5,true,true,0),
        (0.,3,0x1200,0,true,true,1),
    ] {
        let (mut m,shared) = machine(Default::default());
        let unit = shared.borrow().unit();
        m.bus.write32(SYS+0x60,divider).unwrap();
        m.bus.write32(G5,mux).unwrap();
        let mut pad = Pad { mv:0.,high:false,load_pf:load };
        pad.segment(unit,&mut m.bus,0,36,33_000.).unwrap();
        pad.segment(unit,&mut m.bus,36,71,-33_000.).unwrap();
        m.bus.write32(GPIO+0x88,1<<13|1<<7).unwrap();
        m.bus.write32(GPIO+0x4c,32).unwrap();
        counter(&mut m,33,5);
        m.bus.write32(PCNT,1<<18|1024|threshold).unwrap();
        start(&mut m);
        m.bus.observe_gpio(true);
        tick(&mut m,24);
        let events = m.bus.take_gpio_events();
        assert_eq!(events.iter().any(|&(_,pin,v)| pin==5 && v),wire);
        if wire {
            assert!(events.contains(&(24,5,true)));
            assert!(events.contains(&(48,5,false)));
        }
        assert_eq!(m.bus.periph.gpio.irq(),irq,"{load}/{divider}/{threshold}");
        assert_eq!(m.bus.read32(PCNT+0x30).unwrap(),count);
    }
}
