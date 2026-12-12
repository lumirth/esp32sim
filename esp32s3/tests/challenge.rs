//! EX279. Exact inputs and build commands in docs/k150-challenge.md.
//! Flash images only. No host writes to peripheral registers after boot.
use esp32s3::{Machine,board::k150::{machine_with_unit,Inputs,Shared,Unit},timeline::Timeline};
use esp_soc::SocBus as _;
use std::{path::PathBuf,time::Instant};
#[path="../../tests/common.rs"]
mod common;

#[test]
fn bosch_sensorapi_image_is_pinned() {
    // Bosch SensorAPI 41129fc, bmi270.c bmi270_config_file, see BOSCH-LICENSE.
    let data = include_bytes!("../src/board/k150/bmi270.bin");
    assert_eq!(common::sha256_hex(data),"2d75e68e343a13ff99be98261dfbd99d9e8c6f267da9e3c5aeb883276ad178db",
        "extract the original Bosch SensorAPI 41129fc image before building the probe and model");
}

const MS:u64 = 240_000;
struct Run { m:Machine, board:Shared, time:Timeline, wall:Instant }

impl Run {
    fn boot(dir:&str, name:&str, unit:Unit) -> Self {
        Self::configured(dir,name,unit,|_| {})
    }
    fn configured(dir:&str, name:&str, unit:Unit, before_boot:impl FnOnce(&mut Machine)) -> Self {
        let root = PathBuf::from(std::env::var_os("K150_CHALLENGE").expect("set K150_CHALLENGE as in docs/k150-challenge.md"));
        let rom = PathBuf::from(std::env::var_os("ESP32SIM_ROM_DIR").expect("set ESP32SIM_ROM_DIR to web/wasm/fw"));
        let (mut m,board) = machine_with_unit(Inputs { vbus:true,serial_host:true,..Default::default() },unit).unwrap();
        let read = |p:PathBuf| std::fs::read(&p).unwrap_or_else(|e| panic!("build {} first: {e}",p.display()));
        m.load_rom(&read(rom.join("esp32s3_rev0_rom.elf"))).unwrap();
        let path = root.join(dir);
        if name=="firmware.bin" { m.write_flash(0xe000,&read(root.join("boot_app0.bin"))).unwrap(); }
        let images = if name=="firmware.bin" { ["bootloader.bin","partitions.bin",name] }
            else { ["bootloader/bootloader.bin","partition_table/partition-table.bin",name] };
        for (offset,file) in [0,0x8000,0x10000].into_iter().zip(images) {
            m.write_flash(offset,&read(path.join(file))).unwrap();
        }
        m.console.capture = true;
        m.console.mask = 3;
        if dir=="gpio" { m.bus.gpio_set_input(4,false); }
        if name!="firmware.bin" { m.bus.gpio_set_input(5,false); }
        if dir=="wrong" { m.bus.gpio_set_input(6,false); }
        before_boot(&mut m);
        let time = Timeline::batched(&mut m,1,64).unwrap();
        let wall = Instant::now();
        m.boot_rom();
        Self { m, board, time, wall }
    }
    fn text(&self) -> String { String::from_utf8_lossy(&self.m.console.all).into_owned() }
    fn report(&self) -> String {
        let b = self.board.borrow();
        let p = &self.m.bus.periph;
        format!("t={} PC={:x}/{:x} panel={} SPI={}/{} rejected={} faults={:?} IMU ready={} unknown={} faults={:?} drained={} I2S={:?} frames={}\n{}",
            self.m.bus.cycles,self.m.cores[0].pc,self.m.cores[1].pc,b.display_on(),p.spi2.transfers,p.spi3.transfers,
            b.rejected_spi,b.violations,b.imu.ready(self.m.bus.cycles),b.imu.unknown_image,b.imu.violations,b.imu.drained,b.codec_frame_hz(&self.m.bus),
            p.i2s0.frames_out,self.text())
    }
    fn step(&mut self, ticks:u64) {
        let end = self.m.bus.cycles+ticks;
        if let Err(e) = self.time.run_to(&mut self.m,end) { panic!("{e:?} {}",self.report()); }
    }
    fn wait(&mut self, mark:&str) {
        for _ in 0..1500 {
            self.step(MS);
            if self.text().contains(mark) {
                println!("boot to {mark} at {} ticks in {:?}",self.m.bus.cycles,self.wall.elapsed());
                return;
            }
        }
        panic!("missing {mark} {}",self.report());
    }
}

#[test]
#[ignore = "needs generic_gpio build and S3 ROM, see docs/k150-challenge.md"]
fn external_idf_gpio() {
    let mut r = Run::boot("gpio","generic_gpio.bin",Unit::default());
    r.wait("cnt: 0");
    let base = r.m.bus.cycles;
    for i in 1..=6 {
        for pin in [4,5] { r.m.bus.schedule_gpio(base+i*5*MS,pin,Some(i%2==1)).unwrap(); }
    }
    r.step(40*MS);
    let text = r.text();
    for (pin,level,n) in [(4,1,3),(4,0,3),(5,1,3),(5,0,0)] {
        assert_eq!(text.matches(&format!("GPIO[{pin}] intr, val: {level}")).count(),n,"{text}");
    }
}

struct Counts { pulses:usize, irq:usize }
impl Counts {
    fn check(&self) -> Result<(), &'static str> {
        if self.pulses!=120 { return Err("expected 120 hardware counts, route PCNT to G5"); }
        if self.irq==0 || self.irq>self.pulses { return Err("check the GPIO rising-edge handler"); }
        Ok(())
    }
}

fn mixed(dir:&str, program:bool, delay:u64) -> Counts {
    let mut r = Run::boot(dir,"mixed.bin",Unit::default());
    r.m.bus.gpio_set_input(7,!program);
    r.wait("window begin");
    let base = r.m.bus.cycles;
    let frames = r.m.bus.periph.i2s0.frames_out;
    let clocks = r.m.bus.periph.residency().unwrap();
    for i in 0..120 {
        let at = base+delay+i*MS/4;
        r.m.bus.schedule_gpio(at,5,Some(true)).unwrap();
        r.m.bus.schedule_gpio(at+MS/16,5,Some(false)).unwrap();
    }
    let (mut busy,mut dma,mut both) = (0,0,0);
    let mut last_busy = 0;
    let mut report = None;
    for _ in 0..1600 {
        r.step(MS/10);
        let p = &r.m.bus.periph;
        let writing = !r.m.bus.flash_available();
        let moving = p.spi3.has_pending_transfer() && p.gdma.out.iter().any(|ch| ch.peri_sel==1 && ch.desc!=0);
        if writing { last_busy = r.m.bus.cycles-base; }
        busy += usize::from(writing);
        dma += usize::from(moving);
        both += usize::from(writing && moving);
        let text = r.text();
        if let Some((line,_)) = text.split_once("result pulses=").and_then(|(_,tail)| tail.split_once('\n')) {
            report = Some(line.trim().to_string());
            break;
        }
    }
    let p = &r.m.bus.periph;
    let b = r.board.borrow();
    let rates:[u64;6] = std::array::from_fn(|i| p.residency().unwrap()[i]-clocks[i]);
    let elapsed = r.m.bus.cycles-base;
    let n = p.i2s0.frames_out-frames;
    let line = report.unwrap_or_else(|| panic!("missing result: {}",r.report()));
    let (pulses,rest) = line.split_once(" irq=").unwrap();
    let (irq,fifo) = rest.split_once(" fifo=").unwrap();
    let counts = Counts { pulses:pulses.parse().unwrap(),irq:irq.parse().unwrap() };
    println!("{dir} delay={delay} busy={busy} last={last_busy} dma={dma} both={both} rates={rates:?} elapsed={elapsed} frames={n} result {line}");
    for gap in r.text().lines().filter(|s| s.starts_with("gap ")).take(4) { println!("{gap}"); }
    assert!(b.display_on() && b.violations.is_empty() && b.rejected_spi==0);
    let frame = b.frame();
    for y in 50..82 {
        for x in 60..124 {
            assert_eq!(frame[(186-x)*240+y-40],if y%2==0 { 0x07e0 } else { 0xf800 },"{x},{y}");
        }
    }
    assert!(b.imu.violations.is_empty());
    assert_eq!(b.imu.drained,24,"four 100 Hz conversions during the 40–43 ms window");
    assert_eq!(fifo.parse::<u64>().unwrap(),b.imu.drained);
    assert_eq!(b.codec_frame_hz(&r.m.bus),Some(16_000));
    // Each 64-pixel stripe holds 32 little-endian stereo frames.
    assert!(p.i2s0.pcm.len()>=512);
    for (i,&v) in p.i2s0.pcm.iter().take(512).enumerate() {
        assert_eq!(v,if i/32%2==0 { 0xe007u16 as i16 } else { 0xf8 },"audio frame {i}");
    }
    assert!(n.abs_diff(elapsed/15_000)<=1,"16 kHz frame cadence");
    // i2s_std.c creates the APB_MAX lock held by i2s_channel_enable in i2s_common.c.
    assert!(rates[2]>0 && rates[3]>0 && rates[0]==0);
    assert!(dma>0 && p.spi3.transfers>=16);
    assert_eq!(busy>0,program);
    assert_eq!(both>0,program);
    for i in 0..256 { assert_eq!(r.m.bus.flash[0x110000+i],if program {i as u8^0xa5} else {255}); }
    counts
}

#[test]
#[ignore = "needs mixed probe build and S3 ROM, see docs/k150-challenge.md"]
fn external_mixed() {
    let control = mixed("mixed",false,MS);
    control.check().unwrap();
    assert_eq!(control.irq,120);
    for phase in [0,MS/8,MS/4-1] {
        let early = mixed("mixed",true,MS+phase);
        early.check().unwrap();
        assert!(early.irq<control.irq,"expect coalesced GPIO interrupts during flash programming");
    }
    let late = mixed("mixed",true,6*MS);
    late.check().unwrap();
    assert_eq!(late.irq,120);
}

#[test]
#[ignore = "needs wrong-pin build and S3 ROM, see docs/k150-challenge.md"]
fn external_wrong_pin() {
    let wrong = mixed("wrong",false,MS);
    assert_eq!(wrong.irq,120);
    assert_eq!(wrong.pulses,0);
    assert_eq!(wrong.check(),Err("expected 120 hardware counts, route PCNT to G5"));
}

#[test]
#[ignore = "needs mixed probe build and S3 ROM, see docs/k150-challenge.md"]
fn external_sensor_timeout() {
    let mut r = Run::boot("mixed","mixed.bin",Unit { imu_ready_us:100_000,..Unit::default() });
    r.wait("sensor not ready");
    assert!(!r.text().contains("window begin"));
}

#[test]
#[ignore = "needs both sticky firmware builds, boot_app0.bin and S3 ROM"]
fn external_sticky() {
    let mut hello = Run::boot("sticky/.pio/build/r1_hello","firmware.bin",Unit::default());
    hello.step(1000*MS);
    let b = hello.board.borrow();
    let frame = b.frame();
    let gold = frame.iter().filter(|&&v| v==0xfea0).count();
    let ink = frame.iter().filter(|&&v| v==0).count();
    println!("hello at 1s in {:?}: gold={gold} black={ink} {}",hello.wall.elapsed(),hello.report());
    assert!(b.display_on() && hello_frame(&frame));
    assert_eq!(b.rejected_spi,0);
    assert!(b.violations.is_empty());
    drop(b);
    let mut r = Run::boot("sticky/.pio/build/mic_speaker_demo","firmware.bin",Unit::default());
    r.step(1100*MS);
    let first = r.m.bus.periph.spi3.transfers;
    let base = r.m.bus.cycles;
    r.m.bus.schedule_gpio(base+MS,12,Some(false)).unwrap();
    r.m.bus.schedule_gpio(base+120*MS,12,Some(true)).unwrap();
    let mut tone = false;
    let mut vu = false;
    let mut back = false;
    let mut clock = None;
    for _ in 0..100 {
        r.step(10*MS);
        let b = r.board.borrow();
        let frame = b.frame();
        let green = frame.contains(&0x07e0);
        vu |= !tone && green;
        tone |= frame.contains(&0xf81f);
        back |= tone && green && !frame.contains(&0xf81f);
        clock = clock.or_else(|| b.codec_frame_hz(&r.m.bus));
    }
    let p = &r.m.bus.periph;
    println!("mic at 2.1s in {:?}: vu={vu} tone={tone} back={back} clock={clock:?} RX={}/{} TX={}/{} first={first} {}",r.wall.elapsed(),
        p.i2s0.bytes_in,p.i2s1.bytes_in,p.i2s0.frames_out,p.i2s1.frames_out,r.report());
    assert!(r.board.borrow().display_on() && p.spi3.transfers>first && vu);
    assert!(tone && back,"expect VU, tone, then VU again after Side");
    assert_eq!(clock,Some(22_050));
    assert!(p.i2s0.frames_out+p.i2s1.frames_out>0);
    assert!(r.board.borrow().violations.is_empty());
    for program in [&hello,&r] {
        let b = program.board.borrow();
        assert!(!b.imu.unknown_image,"verify M5Unified's BMI270 image against Bosch SensorAPI");
        assert_eq!(b.imu.violations,["write INIT_CTRL=0 before BMI270 configuration data"],
            "check M5Unified 0.3.1 and the INIT_CTRL sequence independently of the frame");
    }
}

// A separate, slow GPIO master. IDF v5.5.1 S3 gpio_reg.h and io_mux_reg.h.
struct Master(Machine);
impl Master {
    fn new() -> Self {
        use emu_core::Bus as _;
        let (mut m,_) = machine_with_unit(Default::default(),Default::default()).unwrap();
        for pin in [47,48] {
            m.bus.write32(0x60009004+pin*4,0x1200).unwrap();
            m.bus.write32(0x60004554+pin*4,256).unwrap();
            m.bus.write32(0x60004074+pin*4,4).unwrap();
        }
        m.bus.write32(0x60004010,3<<15).unwrap();
        m.bus.write32(0x6000402c,3<<15).unwrap();
        Self(m)
    }
    fn drive(&mut self, bits:u32) -> bool {
        use emu_core::Bus as _;
        self.0.bus.write32(0x60004010,bits<<15).unwrap();
        self.0.bus.tick(100);
        self.0.bus.flush_ticks();
        self.0.bus.read32(0x60004040).unwrap()&(1<<15)!=0
    }
    fn start(&mut self) { for pins in [1,3,2,0] { self.drive(pins); } }
    fn stop(&mut self) { for pins in [0,2,3] { self.drive(pins); } }
    fn bit(&mut self, bit:u32) -> bool {
        self.drive(bit);
        let high = self.drive(bit|2);
        self.drive(bit);
        high
    }
    fn write(&mut self, v:u8) -> bool {
        for i in (0..8).rev() { self.bit(u32::from(v>>i&1)); }
        !self.bit(1)
    }
    fn read(&mut self, last:bool) -> u8 {
        let mut v = 0;
        for _ in 0..8 { v = v<<1 | u8::from(self.bit(1)); }
        self.bit(u32::from(last));
        v
    }
}

#[test]
fn software_master_addresses_real_endpoints_only() {
    let mut m = Master::new();
    for absent in [0x44,0x18] {
        m.start();
        assert!(!m.write(absent<<1));
        m.stop();
    }
    m.start();
    assert!(m.write(0xdc) && m.write(0));
    m.start();
    assert!(m.write(0xdd));
    assert_eq!([m.read(false),m.read(true)],[0x50,0x20]);
    assert!(m.drive(1));
    m.stop();
    m.start();
    assert!(m.write(0xdc) && m.write(6) && m.write(0x13));
    m.stop();
    m.start();
    assert!(!m.write(0xd0),"L1 off must disconnect BMI270");
    m.stop();
}

#[test]
fn package_code_is_independent_of_wafer_revision() {
    use emu_core::Bus as _;
    // ESP-IDF v5.5.1 S3 efuse_reg.h, efuse_defs.h.
    let mut bare = esp32s3::machine([0;6]);
    let (mut k,_) = machine_with_unit(Default::default(),Default::default()).unwrap();
    for _ in 0..2 {
        let chip = bare.bus.read32(0x60007050).unwrap();
        let package = k.bus.read32(0x60007050).unwrap();
        assert_eq!(chip>>21&7,0);
        assert_eq!(package>>21&7,1,"set PKG_VERSION to LGA56 in the K150 constructor");
        assert_eq!(package^chip,1<<21);
        k.reboot();
    }
}

// EX279 minimized interrupt loss. IDF v5.5.1 S3 gpio_reg.h, system_reg.h,
// gpio_sig_map.h, pcnt_reg.h and interrupt_core0_reg.h. No CPU service
// during the pulse pair. A second rise crosses PCNT threshold 0.
#[test]
fn two_rises_can_leave_one_gpio_flag_and_an_independent_counter_irq() {
    use emu_core::Bus as _;
    for phase in 1..=6 {
        let (mut m,_) = machine_with_unit(Default::default(),Default::default()).unwrap();
        let b = &mut m.bus;
        b.gpio_set_input(5,false);
        let gates = b.read32(0x600c0018).unwrap();
        for (addr,v) in [(0x600c0060,0),(0x60009018,0x1200),(0x60004088,1<<13|1<<7),
            (0x600041d8,0x85),(0x600c0018,gates|1024),(0x60017000,1<<18|1<<14),
            (0x60017004,2),(0x60017048,1),(0x60017060,0),(0x600c2040,5),(0x600c20a4,9)] {
            b.write32(addr,v).unwrap();
        }
        for i in 0..4 { b.schedule_gpio(phase+i*12,5,Some(i%2==0)).unwrap(); }
        b.tick(4);
        b.flush_ticks();
        b.refresh_irq();
        assert_eq!(b.periph.cpu_lines_both().0&0x220,0x20);
        b.tick(4);
        b.flush_ticks();
        b.refresh_irq();
        assert_eq!(b.read32(0x60017030).unwrap(),2);
        assert_eq!(b.periph.cpu_lines_both().0&0x220,0x220);
        b.write32(0x6000404c,32).unwrap();
        b.refresh_irq();
        assert_eq!(b.periph.cpu_lines_both().0&0x220,0x200);
        b.write32(0x6001704c,1).unwrap();
        b.refresh_irq();
        assert_eq!(b.periph.cpu_lines_both().0&0x220,0);
    }
}

fn hello_frame(frame:&[u16]) -> bool {
    let gold = frame.iter().filter(|&&v| v==0xfea0).count();
    gold>frame.len()/2 && frame.contains(&0) && frame.iter().all(|&v| matches!(v,0|0xfea0))
}

#[test]
#[ignore = "needs sticky r1_hello build, boot_app0.bin and S3 ROM"]
fn external_identification_faults() {
    // Mutate hardware before the ROM reads it. The binary and frame predicate stay fixed.
    for fault in ["QFN56","missing pull-ups"] {
        let mut r = Run::configured("sticky/.pio/build/r1_hello","firmware.bin",Unit::default(),|m| {
            if fault=="QFN56" {
                let e = &mut m.bus.periph.efuse;
                e.ram.write(0x50,e.read(0x50) & !(7<<21));
            } else {
                m.bus.periph.gpio.set_board_pull_ups(0);
            }
        });
        r.step(1000*MS);
        let b = r.board.borrow();
        println!("{fault}: {}",r.report());
        assert!(!hello_frame(&b.frame()) && r.m.bus.periph.spi3.transfers==0,
            "lost sensitivity to {fault}, check PICO identity and open-drain pad resolution");
    }
}

#[test]
fn k150_pullups_survive_reset_but_not_a_low_driver() {
    // K150 v0.6 sheet 2, IDF v5.5.1 S3 io_mux_reg.h and gpio_reg.h.
    use emu_core::Bus as _;
    for fitted in [true,false] {
        let (mut m,_) = machine_with_unit(Default::default(),Default::default()).unwrap();
        if !fitted { m.bus.periph.gpio.set_board_pull_ups(0); }
        for _ in 0..2 {
            for pin in [5u8,47,48] {
                let b = &mut m.bus;
                b.write32(0x60009004+4*u32::from(pin),0x1280).unwrap();
                // M5GFX input_pulldown enables an open drain with OUT high.
                let bank = u32::from(pin>=32)*12;
                b.write32(0x60004008+bank,1<<(pin%32)).unwrap();
                b.write32(0x60004074+4*u32::from(pin),4).unwrap();
                b.write32(0x60004024+bank,1<<(pin%32)).unwrap();
                for held in [false,true,false] {
                    if held { b.gpio_set_input(pin,false); } else { b.gpio_release_input(pin); }
                    b.tick(100);
                    b.flush_ticks();
                    let word = b.read32(if pin<32 { 0x6000403c } else { 0x60004040 }).unwrap();
                    assert_eq!(word & (1<<(pin%32))!=0,fitted && pin!=5 && !held,
                        "check G{pin} pull-ups against weak pulldown, fitted={fitted}, held={held}");
                }
            }
            m.reboot();
        }
    }
}
