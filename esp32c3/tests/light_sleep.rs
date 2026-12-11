//! C3 shares STATE0 and interrupt registers with S3 but has a different wake cause offset.
//! ESP-IDF 5.5.1 soc/esp32c3/register/soc/rtc_cntl_reg.h.
use emu_core::Bus as _;

#[test]
fn light_sleep_wakes_without_reset_and_latches_c3_cause() {
    const RTC: u32 = 0x6000_8000;
    const TIMER: u32 = 1 << 3;
    let mut m = esp32c3::machine([0; 6], 4 << 20);
    m.bus.write32(RTC + 0x3c, TIMER << 15).unwrap();
    m.bus.write32(RTC + 0x18, 1 << 31).unwrap();
    assert!(m.bus.periph.rtc.light_sleep_requested());
    assert!(m.bus.periph.rtc.wake_light_sleep(TIMER));
    assert_eq!(m.bus.read32(RTC + 0xf8).unwrap(), TIMER);
    assert_eq!(m.bus.read32(RTC + 0x44).unwrap(), 1);
    m.bus.write32(RTC + 0x4c, 1).unwrap();
    assert_eq!(m.bus.read32(RTC + 0x44).unwrap(), 0);
    assert!(!m.bus.periph.rtc.light_sleep_requested());
}
