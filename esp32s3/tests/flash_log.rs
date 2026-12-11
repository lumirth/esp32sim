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
