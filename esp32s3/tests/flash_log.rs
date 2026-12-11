//! ESP-IDF 5.5.1 soc/esp32s3/register/soc/{reg_base,spi_mem_reg}.h:
//! SPI1 CMD (FLASH_PP bit 25, FLASH_SE bit 24), ADDR and W0.
use emu_core::Bus as _;
use esp_soc::SocBus as _;

const SPI1: u32 = 0x6000_2000;
fn program(bus: &mut esp32s3::bus::SocBus, at: u32, data: u32) {
    bus.write32(SPI1 + 4, (4 << 24) | at).unwrap();
    bus.write32(SPI1 + 0x58, data).unwrap();
    bus.write32(SPI1, 1 << 25).unwrap();
}

#[test]
fn log_contains_post_command_bytes_in_order() {
    let mut bus = esp32s3::bus::SocBus::new(8192, 0, [0; 6]);
    program(&mut bus, 0, 0);
    assert!(bus.flash_log.is_none());
    bus.flash_log = Some(Vec::new());
    bus.write_flash(4096, &[0xf0, 0xff]).unwrap();
    program(&mut bus, 4096, 0x1234_56af);
    bus.write32(SPI1 + 4, 4096).unwrap();
    bus.write32(SPI1, 1 << 24).unwrap();
    let log = bus.flash_log.unwrap();
    assert_eq!(log.len(), 2);
    assert_eq!(log[0].offset, 4096);
    assert_eq!(log[0].bytes, [0xa0, 0x56, 0x34, 0x12]);
    assert_eq!(log[1].offset, 4096);
    assert_eq!(log[1].bytes, vec![0xff; 4096]);
}

#[test]
fn out_of_range_commands_record_only_the_bytes_that_exist() {
    let mut bus = esp32s3::bus::SocBus::new(4096, 0, [0; 6]);
    bus.flash_log = Some(Vec::new());
    program(&mut bus, 4094, 0x1234_5678);
    program(&mut bus, 4096, 0);
    let log = bus.flash_log.unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].offset, 4094);
    assert_eq!(log[0].bytes, [0x78, 0x56]);
}

#[test]
fn program_poll_cut_and_reboot() {
    use esp32s3::bus::FlashTiming;
    for (timing,us) in [(FlashTiming::TYPICAL,800),(FlashTiming::SLOW,5000)] {
        let mut bus = esp32s3::bus::SocBus::new(8192,0,[0;6]);
        bus.enable_quad_flash_timing(timing);
        bus.flash_log = Some(Vec::new());
        program(&mut bus,8,0);
        assert!(bus.flash_available(),"no WREN, no operation");
        bus.write32(SPI1,1<<30).unwrap();
        program(&mut bus,8,0x12345678);
        assert!(!bus.flash_available());
        bus.write32(SPI1+0x18,1<<31 | 1<<28).unwrap();
        bus.write32(SPI1+0x20,5).unwrap();
        bus.write32(SPI1,1<<18).unwrap();
        assert_eq!(bus.read32(SPI1+0x58).unwrap()&1,1);
        bus.reboot([0;6]); // die remains powered
        bus.tick(us*240-1);
        assert_eq!(bus.read32(SPI1+0x2c).unwrap()&3,1);
        assert!(bus.flash_log.as_ref().unwrap().is_empty());
        assert_eq!(bus.flash[8],255);
        bus.tick(1);
        assert!(bus.flash_available());
        assert_eq!(bus.read32(SPI1+0x2c).unwrap()&3,0);
        assert_eq!(bus.flash_log.as_ref().unwrap().len(),1);
        assert_eq!(bus.flash[8],0x78);
        bus.write32(SPI1,1<<30).unwrap();
        bus.write32(SPI1+4,0).unwrap();
        bus.write32(SPI1,1<<24).unwrap();
        bus.tick(240*69_999);
        assert_eq!(bus.flash_power(false),Some((0,4096)));
        bus.flash_power(true);
        bus.tick(240*700-1);
        assert!(!bus.flash_available());
        bus.tick(1);
        assert!(bus.flash_available());
        bus.tick(240*500_000);
        assert_eq!(bus.flash[8],0x78);
        assert_eq!(bus.flash_log.unwrap().len(),1);
    }
}

#[test]
fn light_sleep_can_keep_or_remove_the_flash_supply() {
    for power_down in [true,false] {
        let mut b = esp32s3::bus::SocBus::new(8192,0,[0;6]);
        b.enable_clocks(Default::default());
        b.enable_quad_flash_timing(esp32s3::bus::FlashTiming::TYPICAL);
        b.write32(SPI1,1<<30).unwrap();
        program(&mut b,0,0);
        for (reg,val) in [(0x7c,u32::from(power_down)<<21),(4,136),(8,1<<16),(0x3c,8<<15),(0x18,1<<31)] {
            b.write32(0x60008000+reg,val).unwrap();
        }
        assert_eq!(b.advance_light_sleep(240000,false),8);
        assert_eq!(b.flash_available(),!power_down);
        assert_eq!(b.flash[0],if power_down { 255 } else { 0 });
    }
}

#[test]
fn sector_erase_blocks_fills_until_commit() {
    use esp32s3::bus::FlashTiming;
    for (timing,us) in [(FlashTiming::TYPICAL,70_000),(FlashTiming::SLOW,500_000)] {
        let mut bus = esp32s3::bus::SocBus::new(65536,65536,[0;6]);
        bus.enable_quad_flash_timing(timing);
        bus.write_flash(0,&[0;4097]).unwrap();
        bus.write32(0x600c5000,0).unwrap();
        bus.write32(0x600c5004,1<<15).unwrap();
        assert_eq!(bus.read32(0x3c000000),Ok(0));
        bus.write32(SPI1,1<<30).unwrap();
        bus.write32(SPI1+4,0).unwrap();
        bus.write32(SPI1,1<<24).unwrap();
        bus.tick(us*240-1);
        assert!(bus.read32(0x3c000000).is_err());
        assert!(bus.read32(0x42000000).is_err());
        assert!(bus.read32(0x3c010000).is_ok());
        assert_eq!(bus.flash[0],0);
        bus.tick(1);
        assert_eq!(bus.read32(0x42000000),Ok(u32::MAX));
        assert_eq!(bus.flash[4096],0);
        assert_eq!(bus.flash_power(false),None);
        assert_eq!(bus.read32(SPI1+0x2c),Ok(255));
        assert!(bus.read32(0x42000000).is_err());
    }
}
