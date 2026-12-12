//! EX280. ESP-IDF v5.5.1 S3 gpio_reg.h, io_mux_reg.h, system_reg.h,
//! gpio_sig_map.h, pcnt_reg.h and rtc_cntl_reg.h. Times are 240 MHz ticks.
use emu_core::Bus as _;
use esp32s3::{board::k150::{machine_with_unit,Pad,Unit},timeline::Timeline};
use esp_soc::SocBus as _;

#[test]
fn a_gpio_rise_one_tick_either_side_of_the_alarm() {
    const RTC:u32 = 0x60008000;
    for khz in [125,136,150] {
        for (rise,wake,cause) in [(239999,239999,4),(240000,240000,12),(240001,240000,8)] {
            for fine in [false,true] {
                let unit = Unit { rc_slow_hz:khz*1000,..Unit::default() };
                let (mut m,_) = machine_with_unit(Default::default(),unit).unwrap();
                let mut time = Timeline::batched(&mut m,1,if fine {1} else {64}).unwrap();
                time.single_tick = fine;
                let b = &mut m.bus;
                b.gpio_set_input(5,false);
                for (addr,v) in [(0x60009018,0x1200),(0x60004088,1<<10|5<<7),
                    (RTC+0x2c,0),(RTC+0x3c,12<<15),(RTC+4,khz),(RTC+8,1<<16),(RTC+0x18,1<<31)] {
                    b.write32(addr,v).unwrap();
                }
                b.schedule_gpio(rise,5,Some(true)).unwrap();
                time.run_to(&mut m,wake-1).unwrap();
                assert!(m.bus.periph.rtc.light_sleep_requested());
                time.run_to(&mut m,wake).unwrap();
                assert_eq!((m.bus.cycles,m.bus.read32(RTC+0x130).unwrap(),m.bus.cpu_cycles()),
                    (wake,cause,0),"inspect sleep ordering at {khz} kHz, rise={rise}, fine={fine}");
            }
        }
    }
}

#[test]
fn input_stage_order_survives_refinement_but_count_depends_on_unit() {
    // 33 µA for 150 ns then reversed for 35 ticks. A tick raises 2 pF
    // by 68.75 mV. At 3300 mV the nominal transitions are 24 and 48.
    // 1980 mV up and 1947 mV down give 29 and 44 after rounding up.
    let narrow = Unit { rising:0.60,falling:0.59,..Unit::default() };
    let high = Unit { l2_mv:3600,rising:0.72,falling:0.60,leakage_na:-50,..Unit::default() };
    for (unit,load,filtered,edges,expected) in [
        (Unit::default(),0.,true,Some((24,48)),[6,6,6]),
        // Bypass presents all 15 ticks to the counter. After the pad
        // filter three phases produce 18 ticks, meeting PCNT equality.
        (narrow,0.,false,Some((29,44)),[6,6,0]),
        (narrow,0.,true,Some((29,44)),[6,3,3]),
        (high,0.,true,None,[0,0,0]),
        (Unit::default(),2.,true,None,[0,0,0]),
    ] {
        for q in [1,64] {
            let mut totals = [0;3];
            for start in 1..=6 {
                let (mut m,_) = machine_with_unit(Default::default(),unit).unwrap();
                m.bus.load_bytes(0x40380000,&[6,255,255]).unwrap(); // j .
                m.cores[0].pc = 0x40380000;
                let mut t = Timeline::batched(&mut m,1,q).unwrap();
                let b = &mut m.bus;
                b.gpio_set_input(5,false);
                let gates = b.read32(0x600c0018).unwrap();
                for (addr,v) in [(0x600c0060,0),(0x60009018,if filtered {0x9200} else {0x1200}),(0x60004088,1<<7|1<<13),
                    (0x600041d8,0x85),(0x60017000,1<<18|1024|3),(0x600c0018,gates|1024),
                    (0x60017060,0),(0x6000404c,32)] { b.write32(addr,v).unwrap(); }
                let mut pad = Pad { mv:0.,high:false,load_pf:load };
                b.observe_gpio(true);
                pad.segment(unit,b,start,start+36,33_000.).unwrap();
                pad.segment(unit,b,start+36,start+71,-33_000.).unwrap();
                t.run_to(&mut m,144).unwrap();
                // The raw log includes the initial drive of every segment, even if unchanged.
                let mut last = false;
                let actual:Vec<_> = m.bus.take_gpio_events().into_iter().filter(|&(_,p,v)|
                    p==5 && std::mem::replace(&mut last,v)!=v).collect();
                let want = edges.map_or_else(Vec::new,|(a,b)|vec![(start+a,5,true),(start+b,5,false)]);
                assert_eq!(actual,want,"check the independently calculated pad crossings");
                let samples = edges.map_or(0,|(a,b)| (start+b)/6-(start+a)/6);
                let irq = if filtered { samples>=3 } else { edges.is_some() };
                let count = if filtered { irq && samples*6>=18 } else { edges.is_some_and(|(a,b)| b-a>=18) };
                let got = (m.bus.periph.gpio.irq(),m.bus.periph.pcnt.cnt[0]);
                assert_eq!(got,(irq,i16::from(count)),"check APB qualification at phase {start}, batch {q}");
                totals[0] += i32::from(!actual.is_empty());
                totals[1] += i32::from(got.0);
                totals[2] += i32::from(got.1);
            }
            assert_eq!(totals,expected);
        }
    }
}
