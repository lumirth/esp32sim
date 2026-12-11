//! IDF 5.5.1 S3 spi_reg.h, gdma_reg.h, timer_group_reg.h, interrupt_core0_reg.h.
//! Direct register drives allow tests on the last clock before DONE.
use emu_core::Bus as _;
use esp_soc::SocBus as _;
use esp32s3::bus::SocBus;
const SPI: u32 = 0x60025000;
const TG: u32 = 0x6001f000;
const SYS: u32 = 0x600c0000;
const START: u32 = 1<<24;
const DONE: u32 = 1<<12;
fn step(b: &mut SocBus,n: u32) { b.tick(n); b.flush_ticks(); b.refresh_irq(); }
fn bus() -> SocBus {
    let mut b = SocBus::new(1<<20,0,[0;6]);
    b.enable_clocks(Default::default());
    b.write32(SYS+0x60,1<<10).unwrap(); // 80 MHz
    b.write32(SPI+0xe8,6).unwrap();
    b.write32(SPI+0x34,DONE).unwrap();
    b.write32(SPI+0x0c,1<<12).unwrap(); // APB / 2
    b.write32(SPI+0x10,1<<27).unwrap();
    b.write32(SPI+0x1c,31).unwrap();
    b
}
const DESC:u32 = 0x3fc90100;
fn dma() -> SocBus {
    let mut b = bus();
    b.write32(DESC,0xc0004004).unwrap();
    b.write32(DESC+4,DESC+64).unwrap();
    b.write32(DESC+8,0).unwrap();
    b.write32(DESC+64,0x44332211).unwrap();
    let ch = &mut b.periph.gdma.out[1];
    ch.peri_sel = 1;
    ch.desc = DESC;
    ch.running = true;
    ch.conf0 = 4;
    b.write32(SPI+0x30,1<<28).unwrap();
    b
}
#[test]
fn dma_ready_by_the_wire_floor_depends_on_fetch_cost() {
    for latency in [0,8,32] {
        let mut b = dma();
        b.set_spi3_dma_fetch_cost(latency);
        b.write32(SPI,START).unwrap();
        step(&mut b,64);
        assert_eq!(b.read32(DESC).unwrap()>>31,u32::from(latency != 0));
        if latency != 0 {
            step(&mut b,latency-1);
            assert_ne!(b.read32(SPI).unwrap()&START,0);
            step(&mut b,1);
        }
        assert_eq!(b.read32(DESC).unwrap()>>31,0);
        assert_eq!(b.read32(SPI).unwrap()&START,0);
    }
}
#[test]
fn reset_cancels_pending_writeback() {
    for delay in [0,32] {
        let mut b = dma();
        b.set_spi3_dma_fetch_cost(delay);
        b.write32(SPI,START).unwrap();
        step(&mut b,16);
        b.write32(SYS+0x20,1<<16).unwrap();
        b.write32(SPI,START).unwrap(); // still held in reset
        assert_eq!(b.read32(SPI).unwrap()&START,0);
        step(&mut b,128);
        assert_ne!(b.read32(DESC).unwrap()>>31,0);
        assert_eq!(b.read32(SPI+0x3c).unwrap()&DONE,0);
    }
}
#[test]
fn dma_timer_and_two_irq_lines() {
    let mut b = dma();
    b.write32(0x600c2000+22*4,5).unwrap();
    b.write32(0x600c2000+50*4,9).unwrap();
    b.write32(TG+0x10,16).unwrap();
    b.write32(TG+0x70,1).unwrap();
    b.write32(TG,0xc0004400).unwrap(); // timer alarm after 32 APB ticks
    b.write32(SPI,START).unwrap();
    step(&mut b,31);
    assert_eq!(b.periph.cpu_lines_both().0 & 0x220,0);
    step(&mut b,1);
    assert_eq!(b.periph.cpu_lines_both().0 & 0x220,0x200);
    step(&mut b,31);
    assert_ne!(b.read32(SPI).unwrap()&START,0);
    assert_ne!(b.read32(DESC).unwrap()>>31,0);
    assert_eq!(b.read32(SPI+0x3c).unwrap()&DONE,0);
    step(&mut b,1);
    assert_eq!(b.read32(SPI).unwrap()&START,0);
    assert_eq!(b.read32(DESC).unwrap()>>31,0);
    assert_eq!(b.periph.cpu_lines_both().0 & 0x220,0x220);
    b.write32(TG+0x7c,1).unwrap();
    b.refresh_irq();
    assert_eq!(b.periph.cpu_lines_both().0 & 0x220,0x20);
}
#[test]
fn clock_source_gate_and_dfs() {
    for (gate, duration) in [(2,128),(6,64)] {
        let mut b = bus();
        b.write32(SPI+0xe8,gate).unwrap();
        b.write32(SPI,START).unwrap();
        step(&mut b,duration-1);
        b.write32(SYS+0x18,0).unwrap();
        step(&mut b,100);
        assert_ne!(b.read32(SPI).unwrap()&START,0);
        b.write32(SYS+0x18,1<<16).unwrap();
        step(&mut b,1);
        assert_eq!(b.read32(SPI).unwrap()&START,0);
    }
    let mut b = bus();
    b.write32(SPI,START).unwrap();
    step(&mut b,32);
    b.write32(SYS+0x60,3).unwrap();
    step(&mut b,31);
    assert_ne!(b.read32(SPI).unwrap()&START,0);
    step(&mut b,1);
    assert_eq!(b.cycles,864);
    assert_eq!(b.read32(SPI).unwrap()&START,0);
}

#[test]
fn usb_configuration_and_frames_do_not_follow_cpu_frequency() {
    let mut b = bus();
    let usb = &mut b.periph.usb;
    usb.host_input(b"before");
    assert!(usb.rx.is_empty());
    assert!(!usb.configure());
    assert!(usb.bus_reset());
    assert_eq!(usb.read(8), (1<<9) | (1<<3));
    assert!(usb.set_address(1) && usb.configure());
    usb.host_input(b"ok");
    assert_eq!(usb.read(0),u32::from(b'o'));
    usb.write(0x14,u32::MAX);
    step(&mut b,79_999);
    assert_eq!(b.periph.usb.read(8)&2,0);
    step(&mut b,1);
    assert_eq!(b.periph.usb.read(8)&2,2);
    b.periph.usb.write(0x14,2);
    b.write32(SYS+0x60,3).unwrap();
    step(&mut b,30_000);
    assert_eq!(b.periph.usb.sof_count,4);
    // A late tick sees one latched bit. It cannot consume three queued SOFs.
    b.periph.usb.write(0x14,2);
    step(&mut b,1);
    assert_eq!(b.periph.usb.read(8)&2,0);
    for frames in [1,1,3,1] {
        b.periph.usb.suspend(true);
        step(&mut b,frames*10_000);
        assert_eq!(b.periph.usb.read(8)&2,0);
        b.periph.usb.suspend(false);
        step(&mut b,10_000);
        assert_eq!(b.periph.usb.read(8)&2,2);
        b.periph.usb.write(0x14,2);
    }
    b.set_usb_serial_host(false);
    assert!(!b.periph.usb.bus_reset());
    b.set_usb_serial_host(true);
    assert!(!b.periph.usb.configured());
    assert!(b.periph.usb.rx.is_empty());
    assert!(b.periph.usb.bus_reset() && b.periph.usb.set_address(7) && b.periph.usb.configure());
    b.periph.usb.write(0x10, 8);
    b.periph.usb.write(0x14, 8);
    b.periph.usb.host_input(b"lost");
    assert!(b.periph.usb.bus_reset());
    assert!(b.periph.usb.rx.is_empty());
    assert_eq!(b.periph.usb.read(0xc), 8, "restore IN_EMPTY on bus reset");
    assert!(!b.periph.usb.configured());
}
