//! Component and cross-domain checks. ESP-IDF v5.5.1 esp32s3 soc headers
//! gpio_reg, io_mux_reg, gpio_sig_map, rtc_cntl_reg, i2s_reg, spi_reg, i2c_reg.
use super::*;
use emu_core::Bus as _;
const MS: u64 = 240_000;
const GPIO: u32 = 0x60004000;
const RTC: u32 = 0x60008000;
fn tick(m: &mut Machine, cpu: u32) {
    m.bus.tick(cpu);
    m.bus.flush_ticks();
}

#[test]
fn retention_follows_the_supplies() {
    let (_,shared) = machine(Default::default());
    let mut b = shared.borrow_mut();
    for (reg,v) in [(0x13,0),(0x10,12),(0x11,12),(7,0x2c),(0xa0,77)] { b.write_pm(reg,v); }
    b.advance(MS);
    b.lcd.gram[0] = 123;
    b.codec[49] = 96;
    b.imu.write(0x41,3,MS);
    b.write_pm(12,0x91);
    assert!(b.pm.l2());
    b.write_pm(12,0xa1);
    assert!(!b.pm.l2());
    assert_eq!(b.lcd.gram[0],0);
    assert_eq!(b.codec[49],96);
    assert_eq!(b.amp.mode,1);
    assert_eq!(b.imu.read(0x41,MS),3);
    b.pm.power_key(true);
    b.advance(2*MS);
    assert!(b.pm.l2());
    assert_eq!(b.pm.read(5),4);
    b.write_pm(12,0xa2);
    b.advance(3*MS);
    assert_eq!(b.pm.read(7),0);
    assert_eq!(b.codec[49],0);
    assert_eq!(b.amp.mode,0);
    assert_eq!(b.pm.read(0xa0),77);
    b.pm.battery_mv = 0;
    b.advance(4*MS);
    b.pm.vbus = true;
    b.advance(5*MS);
    assert!(b.pm.l2());
    assert_eq!(b.pm.read(0xa0),0);
}

#[test]
fn cold_restart_stops_both_clocks_and_resamples_boot() {
    for (command,strap) in [(0xa2,8),(0xa3,0)] {
        let (mut m,shared) = machine(Default::default());
        m.bus.sram[1] = 42;
        m.bus.rtc_slow[0] = 88;
        m.bus.psram[0] = 77;
        m.bus.flash[0] = 32;
        shared.borrow_mut().write_pm(12,command);
        tick(&mut m,1);
        assert!(m.bus.sw_reset());
        assert!(!m.bus.flash_available());
        m.reboot();
        assert!(m.bus.sw_reset(),"early ROM entry must remain blocked");
        let cpu = m.bus.cpu_cycles();
        let off_at = m.bus.cycles;
        tick(&mut m,1000);
        assert_eq!(m.bus.cycles,off_at);
        // 10 ms * ln(2), round up to one reference tick.
        let end = 500*MS+1_663_554;
        assert!(!m.bus.advance_power_off(end-1).unwrap());
        assert_eq!(m.bus.cpu_cycles(),cpu);
        assert!(m.bus.advance_power_off(end).unwrap());
        assert_eq!(m.bus.cycles,end);
        assert_eq!(m.reboot(),1);
        assert!(!m.bus.sw_reset());
        assert_eq!(m.bus.periph.rtc.slow_ticks,0);
        assert_eq!([m.bus.sram[1],m.bus.psram[0],m.bus.rtc_slow[0],m.bus.flash[0]],[0,0,0,32]);
        assert!(m.bus.flash_available());
        assert_eq!(m.bus.read32(GPIO+0x38).unwrap(),strap);
        assert_eq!(m.bus.read32(GPIO+0x3c).unwrap()&1,strap>>3);
        tick(&mut m,20_000_000);
        assert_eq!(m.bus.read32(GPIO+0x3c).unwrap()&1,1);
        assert_eq!(m.bus.read32(GPIO+0x38).unwrap(),strap);
    }
}

#[test]
fn pm_timer_and_raw_l2_cut() {
    let (mut m,shared) = machine(Default::default());
    m.bus.write32(0x600c0060,0).unwrap();
    // M5PM1 usb_interrupt_sleep.ino and timerSet() register sequence.
    for (reg,v) in [(0x38,10),(0x39,0),(0x3a,0),(0x3b,0),(0x3c,11),(0x3d,0xa5)] {
        shared.borrow_mut().write_pm(reg,v);
    }
    tick(&mut m,204_000_000);
    assert_eq!(m.bus.cycles,5100*MS);
    assert_eq!(shared.borrow_mut().pm.read(0x38),5);
    shared.borrow_mut().write_pm(12,0xa1);
    tick(&mut m,1);
    assert!(!m.bus.advance_power_off(10*CPU_HZ-1).unwrap());
    assert_eq!(shared.borrow_mut().pm.read(5),0);
    let release = 10*CPU_HZ+1_663_554;
    assert!(!m.bus.advance_power_off(release-1).unwrap());
    assert_eq!(shared.borrow_mut().pm.read(5),1);
    assert_eq!(shared.borrow_mut().pm.read(0x3c),0);
    assert!(m.bus.advance_power_off(release).unwrap());
    assert_eq!(m.reboot(),1);
    let (mut m,b) = machine(Default::default());
    b.borrow_mut().write_pm(6,0x15);
    tick(&mut m,1);
    assert!(!m.bus.advance_power_off(CPU_HZ).unwrap());
    b.borrow_mut().pm.vbus = true;
    assert!(m.bus.advance_power_off(2*CPU_HZ).unwrap());
    assert_eq!(b.borrow_mut().pm.read(5),2);
}

#[test]
fn key_and_source_irqs_are_write_zero_to_clear() {
    let (_,shared) = machine(Default::default());
    let mut b = shared.borrow_mut();
    for (reg,v) in [(0x16,4),(0x49,0x2b),(0x4a,1)] { b.write_pm(reg,v); }
    b.pm.power_key(true);
    b.advance(50*MS);
    b.pm.power_key(false);
    b.advance(299*MS);
    assert_eq!(b.pm.read(0x42),0);
    b.advance(300*MS);
    assert_eq!(b.pm.read(0x42),1);
    b.pm.vbus = true;
    b.advance(301*MS);
    assert_eq!(b.pm.read(0x41),1);
    b.write_pm(0x42,0xfe);
    assert_eq!(b.pm.read(0x42),0);
    assert_eq!(b.pm.drive(1),Some(false));
    b.write_pm(0x44,1);
    assert_eq!(b.pm.drive(1),None);
    b.write_pm(0x44,0);
    assert_eq!(b.pm.drive(1),Some(false));
    b.write_pm(0x16,0);
    assert_eq!(b.pm.read(0x41),0);
    b.pm.battery_mv = 2400;
    b.advance(302*MS);
    assert!(b.pm.l2());
    b.pm.vbus = false;
    b.advance(303*MS);
    assert!(!b.pm.l2());
    b.pm.battery_mv = 2599;
    b.advance(304*MS);
    assert!(!b.pm.l2());
    b.pm.battery_mv = 2600;
    b.advance(305*MS);
    assert!(b.pm.l2());
}

fn motion(m: &mut Machine,shared: &Shared) {
    m.bus.write32(0x600c0060,0).unwrap();
    tick(m,40_000);
    shared.borrow_mut().imu.write(0x7c,0,MS);
    tick(m,40_000);
    let mut b = shared.borrow_mut();
    b.imu.write(0x59,0,2*MS);
    for &v in include_bytes!("bmi270.bin") { b.imu.write(0x5e,v,2*MS); }
    for (reg,v) in [(0x59,1),(0x53,12),(0x58,4),(0x7d,4)] { b.imu.write(reg,v,2*MS); }
    b.settle(None);
}
#[test]
fn int1_through_supervisor_to_light_sleep() {
    for masked in [false,true] {
        let (mut m,shared) = machine(Default::default());
        motion(&mut m,&shared);
        shared.borrow_mut().write_pm(0x16,4);
        shared.borrow_mut().write_pm(0x43,if masked {16} else {0});
        for (addr,v) in [(0x60009038,0x1300),(GPIO+0xa8,1<<10|4<<7),(RTC+0x2c,0),(RTC+0x3c,4<<15),(RTC+0x18,1<<31)] {
            m.bus.write32(addr,v).unwrap();
        }
        assert_eq!(m.bus.advance_light_sleep(32*MS-1,false),0);
        assert_eq!(m.bus.advance_light_sleep(100*MS,false),if masked {0} else {4});
        assert_eq!(m.bus.cycles,32*MS);
        let mut b = shared.borrow_mut();
        assert_eq!(b.pm.read(0x40),16);
        assert!(!b.imu.int1());
        b.write_pm(0x40,0);
        b.advance(32*MS+37_499);
        assert!(!b.imu.int1());
        b.advance(32*MS+37_500);
        assert!(b.imu.int1());
        assert_eq!(b.pm.read(0x40),16);
        assert_eq!(b.imu.read(0x1d,33*MS),128);
        assert_eq!(b.imu.read(0x1d,33*MS),0);
    }
}
#[test]
fn motion_can_wake_l2_only_with_sensor_supply() {
    for (held,off) in [(false,None),(false,Some(true)),(false,Some(false)),(true,None)] {
        let (mut m,shared) = machine_with_unit(Default::default(),Unit { unpowered_int1:off,..Unit::default() }).unwrap();
        motion(&mut m,&shared);
        for (reg,v) in [(0x18,16),(7,if held {32} else {0}),(12,0xa1)] { shared.borrow_mut().write_pm(reg,v); }
        tick(&mut m,1);
        if off==Some(false) {
            assert!(m.bus.advance_power_off(32*MS-1).unwrap(),"rail collapse itself can supply an edge");
            assert!(!shared.borrow().imu.ready(32*MS));
            continue;
        }
        assert!(!m.bus.advance_power_off(32*MS-1).unwrap());
        assert_eq!(m.bus.advance_power_off(50*MS).unwrap(),held);
        assert_eq!(shared.borrow_mut().pm.read(5),if held {32} else {0});
    }
}

#[test]
fn passive_g5_crossings_reach_the_matrix_and_keep_the_same_unit() {
    for (load,na,edge) in [(0.,0.,Some(15)),(2.,0.,Some(30)),(0.,-40_000.,None)] {
        let (mut m,b) = machine(Default::default());
        for _ in 0..2 {
            m.bus.write32(0x600c0060,0).unwrap();
            let start = m.bus.cycles;
            let unit = b.borrow().unit();
            let mut pad = Pad { mv:0.,high:false,load_pf:load };
            m.bus.write32(0x60009018,0x1300).unwrap();
            m.bus.write32(GPIO+0x154+4*33,0x85).unwrap();
            let gates = m.bus.read32(0x600c0018).unwrap();
            m.bus.write32(0x600c0018,gates|1024).unwrap();
            m.bus.write32(0x60017060,0).unwrap();
            m.bus.write32(0x60017000,1<<18).unwrap();
            pad.segment(unit,&mut m.bus,start,start+240,na).unwrap();
            assert_eq!(m.bus.periph.clock.rates.as_ref().unwrap().next_input(),edge.map_or(u64::MAX,|e| start+e));
            tick(&mut m,40);
            assert_eq!(m.bus.periph.gpio.level(5),edge.is_some());
            assert_eq!(m.bus.read32(0x60017030).unwrap(),u32::from(edge.is_some()));
            m.reboot();
        }
    }
}
#[test]
fn fixed_specimen_changes_a_borderline_sample() {
    for (mv,leak,high) in [(3000,50,true),(3600,-50,false)] {
        let unit = Unit { l2_mv:mv,leakage_na:leak,rc_slow_hz:120_000,chip_pu_ratio:0.75,..Unit::default() };
        let (mut m,board) = machine_with_unit(Default::default(),unit).unwrap();
        for _ in 0..2 {
            m.bus.write32(0x600c0060,0).unwrap();
            let u = board.borrow().unit();
            let mut pad = Pad { mv:0.,high:false,load_pf:8. };
            m.bus.write32(0x60009018,0x1200).unwrap();
            let now = m.bus.cycles;
            pad.segment(u,&mut m.bus,now,now+240,16_500.).unwrap();
            tick(&mut m,40);
            assert_eq!(m.bus.periph.gpio.level(5),high);
            assert_eq!(m.bus.periph.clock.rates.as_ref().unwrap().inputs.rc_slow,120_000);
            assert_eq!(u.reset_ticks(),3_327_107);
            m.reboot();
        }
    }
}

fn i2c(m: &mut Machine, addr:u32, reg:u32, value:u32) {
    for (pin,signal) in [(47,90),(48,89)] {
        m.bus.write32(0x60009004+4*pin,0x1200).unwrap();
        m.bus.write32(GPIO+0x154+4*signal,128+pin).unwrap();
        m.bus.write32(GPIO+0x554+4*pin,signal).unwrap();
    }
    for (offset,v) in [(0,49),(0x38,50),(0x54,0),(0x24,u32::MAX),(0x1c,addr<<1),(0x1c,reg),(0x1c,value),
        (0x58,6<<11),(0x5c,1<<11|259),(0x60,2<<11),(4,32)] {
        m.bus.write32(0x60013000+offset,v).unwrap();
    }
}

#[test]
fn routed_pm_cut_at_data_ack_precedes_stop() {
    let (mut m,b) = machine(Default::default());
    m.bus.write32(0x600c0060,0).unwrap();
    assert_eq!(m.bus.periph.frequencies(),(40_000_000,40_000_000));
    // SPI_MEM WREN and a four-byte program at offset 8 (spi_mem_reg.h).
    for (offset,v) in [(0,1<<30),(4,4<<24|8),(0x58,0x12345678),(0,1<<25)] {
        m.bus.write32(0x60002000+offset,v).unwrap();
    }
    assert!(!m.bus.flash_available());
    i2c(&mut m,0x6e,12,0xa1);
    tick(&mut m,2701);
    assert!(b.borrow().pm.l2());
    tick(&mut m,1);
    assert!(!b.borrow().pm.l2());
    assert!(m.bus.sw_reset());
    assert_eq!(m.bus.cycles,2702*6);
    assert_eq!(m.bus.last_interrupted_flash_range(),Some((8,4)));
    assert!(!m.bus.advance_power_off(CPU_HZ).unwrap());
}

#[test]
fn shared_control_bus_with_pixel_audio_motion_usb_and_emitter_load() {
    let (mut m,b) = machine(Inputs { serial_host:true,vbus:true,..Inputs::default() });
    motion(&mut m,&b);
    for (reg,v) in [(0x13,0),(0x10,12),(0x11,12),(6,31)] {
        i2c(&mut m,0x6e,reg,v);
        tick(&mut m,2704);
    }
    for (pin,sig) in [(18,23),(17,22),(15,24),(14,25),(21,256),(46,256),(39,68),(40,66),(41,71),(45,256)] {
        m.bus.write32(0x60009004+4*pin,0x1000).unwrap();
        m.bus.write32(GPIO+0x554+4*pin,sig).unwrap();
    }
    for (offset,mask) in [(0x20,1<<21),(4,1<<21),(0x2c,3<<13),(0x10,1<<14)] {
        m.bus.write32(GPIO+offset,mask).unwrap();
    }
    tick(&mut m,4_800_000);
    let spi = 0x60025000;
    for (reg,v) in [(0xe8,6),(12,1<<12),(0x10,1<<27),(0x1c,7),(0x98,0x11),(0,1<<24)] {
        m.bus.write32(spi+reg,v).unwrap();
    }
    tick(&mut m,16);
    assert!(!b.borrow().lcd.sleeping);
    tick(&mut m,360_000);
    let before = m.bus.cycles;
    assert!(before<132*MS && before+MS>132*MS);
    assert_eq!(b.borrow_mut().imu.read(0x1d,before),128);
    let usb = &mut m.bus.periph.usb;
    assert!(usb.bus_reset() && usb.set_address(1) && usb.configure());
    let frames = usb.sof_count;
    let desc = 0x3fc90100;
    for (offset,v) in [(0,0xc0400400),(4,desc+64),(8,0)] { m.bus.write32(desc+offset,v).unwrap(); }
    let ch = &mut m.bus.periph.gdma.out[0];
    ch.peri_sel = 3;
    ch.desc = desc;
    ch.running = true;
    let audio = &mut m.bus.periph.i2s0;
    for (reg,v) in [(0x34,2<<27|1<<26|25),(0x2c,15<<18|15<<13|3<<7),(0x54,1<<16|3),(0x24,4)] {
        audio.write(reg,v);
    }
    assert_eq!(b.borrow().codec_frame_hz(&m.bus),Some(50_000));
    assert!(b.borrow().ir_powered());
    assert_eq!(b.borrow().amp.mode,1);
    i2c(&mut m,0x18,0x31,0x60);
    m.bus.write32(spi+0x98,0x29).unwrap();
    m.bus.write32(spi,1<<24).unwrap();
    tick(&mut m,15);
    assert!(!b.borrow().display_on());
    tick(&mut m,1);
    assert!(b.borrow().display_on());
    m.bus.write32(spi+0x98,0x2c).unwrap();
    m.bus.write32(spi,1<<24).unwrap();
    tick(&mut m,16);
    m.bus.write32(GPIO+0x14,1<<13).unwrap();
    m.bus.write32(spi+0x1c,15).unwrap();
    m.bus.write32(spi+0x98,0xf8).unwrap();
    m.bus.write32(spi,1<<24).unwrap();
    tick(&mut m,31);
    assert_eq!(b.borrow().lcd.gram[0],0);
    tick(&mut m,1);
    assert_eq!(b.borrow().lcd.gram[0],0xf800);
    tick(&mut m,2685-48);
    assert!(!b.borrow().codec_muted());
    tick(&mut m,3);
    assert!(b.borrow().codec_muted());
    tick(&mut m,40_000-2704);
    assert_eq!(m.bus.periph.usb.sof_count,frames+1);
    assert_eq!(b.borrow_mut().imu.read(0x1d,m.bus.cycles),128);
    assert_eq!(m.bus.periph.i2s0.frames_out,50);
    assert_eq!(m.bus.periph.gdma.out[0].buf_pos,200);
    assert!(b.borrow().violations.is_empty());
    assert_eq!(b.borrow().rejected_spi,0);
    m.bus.write32(GPIO+0x554+4*46,25).unwrap();
    assert!(!b.borrow().ir_powered());
    assert!(b.borrow().display_on());
    assert!(b.borrow().imu.ready(m.bus.cycles));
}

#[test]
#[ignore = "needs the S3 mask ROM from tools/fetch-demo-assets.sh"]
fn download_command_enters_the_rom_loader() {
    use crate::timeline::Timeline;
    let dir = std::path::PathBuf::from(std::env::var_os("ESP32SIM_ROM_DIR").expect("set ESP32SIM_ROM_DIR to web/wasm/fw"));
    let (mut m,_) = machine(Inputs { vbus:true,serial_host:true,..Default::default() });
    m.load_rom(&std::fs::read(dir.join("esp32s3_rev0_rom.elf")).unwrap()).unwrap();
    let mut t = Timeline::batched(&mut m,2,64).unwrap();
    m.console.capture = true;
    m.console.mask = 3;
    m.bus.write32(0x600c0060,0).unwrap();
    let usb = &mut m.bus.periph.usb;
    assert!(usb.bus_reset() && usb.set_address(1) && usb.configure());
    i2c(&mut m,0x6e,12,0xa3);
    tick(&mut m,2702);
    assert!(m.bus.sw_reset());
    assert!(m.bus.advance_power_off(CPU_HZ).unwrap());
    m.reboot();
    assert!(!m.bus.periph.usb.configured());
    for _ in 0..20 {
        let until = m.bus.cycles+10*MS;
        t.run_to(&mut m,until).unwrap();
        if String::from_utf8_lossy(&m.console.uart0).contains("waiting for download") { return; }
    }
    panic!("PM1 download did not reach the ROM loader: {}",String::from_utf8_lossy(&m.console.uart0));
}

#[test]
fn timer_reload_irq_latch_and_gpio_conflicts() {
    let (_,b) = machine(Default::default());
    let mut b = b.borrow_mut();
    b.write_pm(0x18,31);
    assert_eq!(b.pm.read(0x18),0);
    assert_eq!(b.violations.len(),1);
    for (reg,v) in [(0x38,2),(0x3c,9),(0x16,4)] { b.write_pm(reg,v); }
    b.advance(CPU_HZ);
    assert_eq!(b.pm.read(0x38),1);
    b.write_pm(0x3d,0xa5);
    b.advance(3*CPU_HZ-1);
    assert_eq!(b.pm.read(5),0);
    b.advance(3*CPU_HZ);
    assert_eq!(b.pm.read(5),1);
    b.write_pm(0x42,0);
    assert_eq!(b.pm.read(0x42),2);
    b.write_pm(5,0);
    b.write_pm(0x42,0);
    assert_eq!(b.pm.read(0x42),0);
}
#[test]
fn held_click_and_double_click_have_different_power_effects() {
    for lock in [false,true] {
        let (_,shared) = machine(Default::default());
        let mut b = shared.borrow_mut();
        b.write_pm(0x49,if lock {0xaa} else {0x2a});
        b.pm.power_key(true);
        b.advance(2*CPU_HZ-1);
        assert!(b.pm.l2());
        b.advance(2*CPU_HZ);
        assert_eq!(b.pm.l2(),lock);
        b.advance(3*CPU_HZ-1);
        assert_eq!(b.pm.boot_low_until.is_none(),lock);
    }
    let (_,shared) = machine(Default::default());
    let mut b = shared.borrow_mut();
    for ms in [0,100] {
        b.advance(ms*MS);
        b.pm.power_key(true);
        b.advance((ms+50)*MS);
        b.pm.power_key(false);
    }
    b.advance(CPU_HZ);
    assert!(!b.pm.l2());
    assert_eq!(b.pm.resets,0);
}

#[test]
fn changing_master_keeps_the_device_pointer() {
    let (mut m,_) = machine(Default::default());
    let mut writer = m.bus.periph.i2c[0].detach(0x6e).unwrap();
    let mut reader = m.bus.periph.i2c[1].detach(0x6e).unwrap();
    assert!(writer.start(false) && writer.write(2));
    writer.stop();
    assert!(reader.start(true));
    assert_eq!(reader.read(),5);
    reader.stop();
    assert!(writer.start(true));
    assert_eq!(writer.read(),6);
}
#[test]
fn status_read_releases_latched_int1_but_data_read_only_clears_freshness() {
    let (mut m,shared) = machine(Default::default());
    motion(&mut m,&shared);
    let mut b = shared.borrow_mut();
    b.imu.write(0x55,1,2*MS);
    b.advance(33*MS);
    assert!(!b.imu.int1());
    assert_eq!(b.imu.read(3,33*MS)&128,128);
    b.imu.read(0x10,33*MS);
    assert_eq!(b.imu.read(3,33*MS)&128,0);
    assert!(!b.imu.int1());
    assert_eq!(b.imu.read(0x1d,33*MS),128);
    assert!(b.imu.int1());
}

#[test]
fn timer_does_not_survive_an_earlier_wake_disarm_or_supply_loss() {
    for action in 0..3 {
        let (_,b) = machine(Default::default());
        let mut b = b.borrow_mut();
        b.write_pm(0x38,10);
        b.write_pm(0x3c,11);
        if action==0 { b.write_pm(0x3c,0); }
        b.write_pm(12,0xa1);
        b.advance(CPU_HZ);
        match action {
            1 => {
                b.pm.power_key(true);
                b.advance(2*CPU_HZ);
                assert_eq!(b.pm.read(5),4);
                b.write_pm(12,0xa1);
            }
            2 => b.pm.battery_mv = 0,
            _ => {}
        }
        b.advance(3*CPU_HZ);
        assert_eq!(b.pm.read(0x3c),0);
        b.advance(11*CPU_HZ);
        assert!(!b.pm.l2());
        assert_eq!(b.pm.read(5)&1,0);
    }
}

#[test]
fn boost_and_external_sources_share_adc_but_not_insertion_events() {
    fn mv(pm:&mut Pm1, reg:u8) -> u16 { u16::from_le_bytes([pm.read(reg),pm.read(reg+1)]) }
    let (_,b) = machine(Inputs { vbus:true,..Default::default() });
    let mut b = b.borrow_mut();
    b.write_pm(0x16,4);
    assert_eq!(mv(&mut b.pm,0x24),5000);
    assert_eq!(mv(&mut b.pm,0x26),0);
    b.write_pm(6,0x1f);
    b.advance(MS);
    assert_eq!(mv(&mut b.pm,0x26),5000);
    assert_eq!(b.pm.read(4),5);
    assert_eq!(b.pm.read(0x41),0);
    b.write_pm(6,0x17);
    b.pm.grove_in = true;
    b.advance(2*MS);
    assert_eq!(mv(&mut b.pm,0x26),5000);
    assert_eq!(b.pm.read(4),7);
    assert_eq!(b.pm.read(0x41),4);
    b.write_pm(0x41,0);
    b.write_pm(6,0x1f);
    assert_eq!(b.violations.len(),1);
    b.advance(3*MS);
    b.write_pm(6,0x17);
    b.advance(4*MS);
    assert_eq!(b.pm.read(0x41),0);
    b.pm.vbus = false;
    b.advance(5*MS);
    assert_eq!(mv(&mut b.pm,0x24),0);
    assert_eq!(b.pm.read(4),6);
}

#[test]
fn watermark_level_status_and_pyg4_are_separate() {
    for latch in [false,true] {
        let (mut m,shared) = machine(Default::default());
        motion(&mut m,&shared);
        let mut b = shared.borrow_mut();
        assert_eq!(b.imu.read(0x47,2*MS),2);
        for (reg,v) in [(0x46,12),(0x47,0),(0x49,0x40),(0x58,2),(0x55,u8::from(latch))] {
            b.imu.write(reg,v,2*MS);
        }
        b.write_pm(0x16,4);
        b.write_pm(0x15,1); // weak pull-up must not mask a low
        b.advance(42*MS-1);
        assert_eq!(b.imu.read(0x24,42*MS-1),6);
        assert_eq!(b.pm.read(0x40),0);
        b.advance(42*MS);
        assert_eq!(b.imu.read(0x24,42*MS),12);
        assert_eq!(b.pm.read(0x40),16);
        assert_eq!(b.imu.read(0x1d,42*MS),130);
        assert!(!b.imu.int1());
        b.write_pm(0x40,0);
        for _ in 0..6 { b.imu.read(0x26,42*MS); }
        b.settle(None);
        assert_eq!(b.imu.int1(),!latch);
        assert_eq!(b.pm.read(0x40)!=0,!latch);
        assert_eq!(b.imu.read(0x1d,42*MS),2);
        b.settle(None);
        assert!(b.imu.int1());
        assert_eq!(b.pm.read(0x40),16);
        assert_eq!(b.imu.read(0x1d,42*MS),0);
        b.imu.write(0x58,1,42*MS);
        // One frame drained. Conversion 340 is the first with 339 frames stored.
        b.advance(3422*MS-1);
        assert!(b.imu.int1());
        assert_eq!(b.imu.read(0x1d,3422*MS-1)&1,0);
        b.advance(3422*MS);
        assert_eq!(b.imu.read(0x1d,3422*MS)&1,1);
        assert!(!b.imu.int1());
        b.imu.write(0x49,0x50,3422*MS);
        assert_eq!(b.imu.read(0x24,3422*MS),0);
        assert_eq!(b.imu.read(0x25,3422*MS),0);
    }
}

#[test]
fn phase_can_hide_a_pulse_but_not_a_latch() {
    for latch in [false,true] {
        for phase in [0,37_499,37_500,47_999] {
            let unit = Unit { pm_scan_ticks:48_000,pm_scan_phase:phase,..Default::default() };
            let (mut m,shared) = machine_with_unit(Default::default(),unit).unwrap();
            motion(&mut m,&shared);
            let mut b = shared.borrow_mut();
            b.write_pm(0x16,4);
            b.imu.write(0x55,u8::from(latch),2*MS);
            b.advance(33*MS);
            assert_eq!(b.pm.read(0x40)!=0,latch || phase<37_500,"{phase}/{latch}");
        }
    }
}

#[test]
fn slpout_wait_depends_on_reset_kind_and_initial_mode() {
    for (software,asleep,wait) in [(false,true,5*MS),(false,false,120*MS),(true,true,120*MS)] {
        for at in [wait-1,wait] {
            let (_,shared) = machine(Default::default());
            let mut b = shared.borrow_mut();
            b.lcd.sleeping = asleep;
            b.release = Some(0);
            b.advance(10*MS);
            if software { b.panel_byte(1); } else { b.panel_reset(); b.release = Some(10*MS); }
            assert!(b.violations.is_empty());
            b.advance(10*MS+at);
            b.panel_byte(0x11);
            assert_eq!(b.violations.is_empty(),at==wait,"software={software}, asleep={asleep}, at={at}");
        }
    }
}

#[test]
fn one_more_conversion_distinguishes_fifo_stop_and_overwrite() {
    // Bosch DS000-08 §4.7. The 2048-byte FIFO fits 341 complete frames.
    for stop in [false,true] {
        let (mut m,shared) = machine(Default::default());
        motion(&mut m,&shared);
        let mut b = shared.borrow_mut();
        b.imu.acceleration = |t| [if t==32*MS { 1. } else { -1. },0.,0.];
        b.imu.write(0x48,u8::from(stop),2*MS);
        b.imu.write(0x49,0x40,2*MS);
        for n in [340,341,342] {
            let t = (22+10*n)*MS;
            b.advance(t);
            let len = u16::from_le_bytes([b.imu.read(0x24,t),b.imu.read(0x25,t)]);
            assert_eq!(len,6*n.min(341) as u16);
        }
        let now = b.now;
        let x = i16::from_le_bytes([b.imu.read(0x26,now),b.imu.read(0x26,now)]);
        assert_eq!(x,if stop { 4096 } else { -4096 });
    }
}
