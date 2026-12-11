//! ESP-IDF 5.5.1 soc/esp32s3/register/soc/rtc_cntl_reg.h and esp_hw_support/port/esp32s3/rtc_sleep.c.
use emu_core::Bus as _;
use esp32s3::Stop;

const RTC: u32 = 0x6000_8000;
const STATE: u32 = RTC + 0x18;
const WAKE: u32 = RTC + 0x3c;
const ENA: u32 = RTC + 0x40;
const RAW: u32 = RTC + 0x44;
const ST: u32 = RTC + 0x48;
const CLR: u32 = RTC + 0x4c;
const TIMER: u32 = 1 << 3;
const GPIO: u32 = 1 << 2;

#[test]
fn pause_resume_and_selective_interrupt_clear() {
    let mut m = esp32s3::machine([0; 6]);
    let pc = 0x4038_0000;
    m.bus.load_bytes(pc, &[0x06, 0xff, 0xff]).unwrap(); // j self
    m.cores[0].pc = pc;
    m.bus.write32(WAKE, TIMER << 15).unwrap();
    m.bus.write32(STATE, 1 << 31).unwrap();
    let pause = |bus: &esp32s3::bus::SocBus| bus.periph.rtc.light_sleep_requested();
    assert!(matches!(m.run_until(100, pause), Stop::Halted));
    assert_eq!(m.cores[0].insn_count, 0);
    assert!(!m.bus.periph.rtc.wake_light_sleep(GPIO));
    assert!(m.bus.periph.rtc.wake_light_sleep(TIMER | GPIO));
    assert!(!m.bus.periph.rtc.wake_light_sleep(TIMER));
    assert_eq!(m.bus.read32(RTC + 0x130).unwrap(), TIMER);
    assert_eq!(m.bus.read32(ST).unwrap(), 0);
    assert_eq!(m.bus.read32(RAW).unwrap(), 1);
    m.bus.write32(ENA, 1).unwrap();
    assert_eq!(m.bus.read32(ST).unwrap(), 1);
    m.bus.write32(RAW, 0).unwrap();
    m.bus.write32(CLR, 2).unwrap();
    assert_eq!(m.bus.read32(RAW).unwrap(), 1);
    m.bus.write32(CLR, 1).unwrap();
    assert_eq!(m.bus.read32(RAW).unwrap(), 0);
    assert_eq!(m.bus.read32(ST).unwrap(), 0);
    assert_eq!(m.bus.read32(CLR).unwrap(), 0);
    assert!(matches!(m.run_until(100, pause), Stop::MaxInsns));
    assert!(m.cores[0].insn_count > 0);
}

#[test]
fn deep_sleep_stays_with_the_soc() {
    let mut m = esp32s3::machine([0; 6]);
    m.bus.write32(WAKE, TIMER << 15).unwrap();
    m.bus.write32(RTC + 0x90, 1 << 31).unwrap();
    m.bus.write32(STATE, 1 << 31).unwrap();
    assert!(m.bus.periph.rtc.deep_sleep);
    assert!(!m.bus.periph.rtc.light_sleep_requested());
    assert!(!m.bus.periph.rtc.wake_light_sleep(TIMER));
}

#[test]
fn checks_again_after_running_a_round() {
    let mut m = esp32s3::machine([0; 6]);
    let pc = 0x4038_0000;
    m.bus.load_bytes(pc, &[0x06, 0xff, 0xff]).unwrap();
    m.cores[0].pc = pc;
    m.quantum = 8;
    assert!(matches!(m.run_until(100, |bus| bus.cycles >= 8), Stop::Halted));
    assert_eq!(m.cores[0].insn_count, 8);
}
