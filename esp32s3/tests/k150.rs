//! Exercise the same board as a guest would, without an application dependency.
use emu_core::Bus as _;
use esp32s3::board::k150::{machine, Inputs};
use esp_soc::SocBus as _;
use esp32s3::timeline::Timeline;

#[test]
fn package_and_reset_straps() {
    for download in [false,true] {
        let (mut m,_) = machine(Inputs { download,..Default::default() });
        assert_eq!((m.bus.flash.len(),m.bus.psram.len()),(8<<20,8<<20));
        assert!(!m.bus.periph.spi1.octal_flash);
        assert_eq!(m.bus.periph.spi1.psram_mr[2] & 7,3);
        assert_eq!(m.bus.periph.spi1.jedec[2],23);
        let strap = u32::from(!download)<<3;
        assert_eq!(m.bus.read32(0x60004038).unwrap(),strap);
        m.bus.gpio_set_input(0,download);
        m.bus.write32(0x60004014,1<<14).unwrap();
        assert_eq!(m.bus.read32(0x60004038).unwrap(),strap);
    }
}

#[test]
#[ignore = "needs the S3 mask ROM and hello images from tools/fetch-demo-assets.sh"]
fn normal_and_download_rom_boot() {
    let dir = std::path::PathBuf::from(std::env::var_os("ESP32SIM_ROM_DIR").expect("set ESP32SIM_ROM_DIR to web/wasm/fw"));
    for (download,priced) in [(true,0),(false,0),(false,1),(false,2)] {
        let (mut m,_) = machine(Inputs { download,..Default::default() });
        m.load_rom(&std::fs::read(dir.join("esp32s3_rev0_rom.elf")).unwrap()).unwrap();
        for (offset,name) in [(0,"hello-bootloader.bin"),(0x8000,"hello-ptable.bin"),(0x10000,"hello_world.bin")] {
            m.write_flash(offset,&std::fs::read(dir.join("public").join(name)).unwrap()).unwrap();
        }
        m.console.capture = true;
        m.console.mask = 3;
        let mut time = if priced == 2 {
            esp32s3::service::attach(&mut m,esp32s3::service::Profile::payload_only()).unwrap();
            Timeline::default()
        } else if priced == 1 {
            m.set_cost_model(Box::new(esp32s3::ApproximateCostModel::default())).unwrap();
            Timeline::default()
        } else { Timeline::batched(&mut m,2,64).unwrap() };
        m.boot_rom();
        let message = if download { "waiting for download" } else { "Hello world" };
        for _ in 0..100 {
            let until = m.bus.cycles + 2_400_000;
            time.run_to(&mut m,until).unwrap();
            if String::from_utf8_lossy(&m.console.uart0).contains(message) { break; }
        }
        if let Some(s) = m.bus.observations() {
            assert!(s.fills[1] > 0 && s.hits[1] > 0 && s.unsupported.is_none(),"{s:?}");
        }
        let text = String::from_utf8_lossy(&m.console.uart0);
        assert!(text.contains(message), "expected {message}, got {text}");
    }
}

#[test]
#[ignore = "needs ESP-IDF locks probe and ESP32SIM_ROM_DIR"]
fn external_freertos_locks_and_independent_counters() {
    let dir = std::path::PathBuf::from(std::env::var_os("K150_PROBE").expect("set K150_PROBE to build directory of esp32s3/probes/locks"));
    let rom = std::path::PathBuf::from(std::env::var_os("ESP32SIM_ROM_DIR").expect("set ESP32SIM_ROM_DIR to web/wasm/fw"));
    let (mut m,_) = machine(Default::default());
    m.load_rom(&std::fs::read(rom.join("esp32s3_rev0_rom.elf")).unwrap()).unwrap();
    for (offset,name) in [(0,"bootloader/bootloader.bin"),(0x8000,"partition_table/partition-table.bin"),(0x10000,"locks.bin")] {
        m.write_flash(offset,&std::fs::read(dir.join(name)).unwrap()).unwrap();
    }
    m.console.capture = true;
    m.console.mask = 3;
    let mut time = Timeline::batched(&mut m,1,64).unwrap();
    m.boot_rom();
    let mut last: Option<[u64;6]> = None;
    for (msg,index) in [("window both",0),("window apb",3),("window idle",2),("locks done",0)] {
        for _ in 0..600 {
            let until = m.bus.cycles + 240_000;
            time.run_to(&mut m,until).unwrap();
            if String::from_utf8_lossy(&m.console.uart0).contains(msg) { break; }
        }
        let out = String::from_utf8_lossy(&m.console.uart0);
        assert!(out.contains(msg),"missing {msg}: {out}");
        let clock = m.bus.periph.residency().unwrap();
        if let Some(prev) = last {
            let elapsed: [u64;6] = std::array::from_fn(|i| clock[i]-prev[i]);
            assert!(elapsed[index] > 240_000*30,"before {msg}, expected >30 ms at rate index {index}, got {elapsed:?} in reference ticks");
        }
        last = Some(clock);
    }
    let out = String::from_utf8_lossy(&m.console.uart0);
    let ratio: u32 = out.split_once("cycles/us ").unwrap().1.split_whitespace().next().unwrap().parse().unwrap();
    assert!((159..=161).contains(&ratio),"CCOUNT per system timer microsecond: {ratio}");
}

#[test]
fn board_i2c_route_and_xtal_timing() {
    for (controller,sda) in [(0x60013000,90),(0x60027000,92)] {
        for (div,clocks) in [(0,904),(3,226)] {
            let (mut m,_) = machine(Default::default());
            let b = &mut m.bus;
            b.write32(0x600c0060,div).unwrap();
            for (pin,signal) in [(47,sda),(48,sda-1)] {
                b.write32(0x60009004+4*pin,0x1200).unwrap();
                b.write32(0x60004154+4*signal,128+pin).unwrap();
                b.write32(0x60004554+4*pin,signal).unwrap();
            }
            b.write32(controller,49).unwrap();
            b.write32(controller+0x38,50).unwrap();
            b.write32(controller+0x54,0).unwrap();
            for (addr,ack) in [(0x6e,true),(0x68,true),(0x18,false),(0x6e,false)] {
                if addr==0x6e && !ack { b.write32(0x60004554+4*47,256).unwrap(); }
                for (reg,val) in [(0x24,u32::MAX),(0x1c,addr<<1),(0x58,6<<11),(0x5c,1<<11 | 257),(0x60,2<<11),(4,32)] {
                    b.write32(controller+reg,val).unwrap();
                }
                b.tick(clocks-1);
                if ack { assert_ne!(b.read32(controller+8).unwrap()&16,0); }
                b.tick(1);
                assert_eq!(b.read32(controller+8).unwrap()&16,0);
                assert_eq!(b.read32(controller+0x20).unwrap() & 0x480,if ack { 128 } else { 1024 });
            }
        }
    }
}

#[test]
fn supply_alone_has_no_host_or_frames() {
    let (mut m,b) = machine(Inputs { vbus:true,..Default::default() });
    m.bus.tick(40_000);
    m.bus.flush_ticks();
    assert!(b.borrow().pm.vbus);
    assert_eq!(m.bus.periph.usb.sof_count,0);
    assert!(!m.bus.periph.usb.bus_reset());
    m.bus.set_usb_serial_host(true);
    assert!(m.bus.periph.usb.bus_reset());
}
