//! M5Stack StickS3 K150, schematic v0.6 sheets 1–4. Physical inputs are independent of the guest.
mod audio;
pub use audio::Amp;
mod imu;
mod power;
mod wire;
mod unit;
pub use unit::{Unit,Pad};
use esp_soc::board::ProcessorPower;
pub use imu::Bmi270;
pub use power::Pm1;
use crate::{Machine, bus::SocBus, periph::CPU_HZ};
use esp_soc::{SocBus as _, board::{BoardModel, SpiPins}, devices::dcs_panel::DcsPanel};
use esp_periph::i2c::I2cDevice;
use std::{cell::RefCell, rc::Rc};

pub const FRONT: u8 = 11;
pub const SIDE: u8 = 12;
/// CN2 pin 16. No external sensor load is assumed.
pub const EXPANSION_G5: u8 = 5;
pub type Shared = Rc<RefCell<Board>>;
#[derive(Clone, Copy)]
pub struct Inputs {
    pub mac: [u8;6],
    pub vbus: bool,
    pub serial_host: bool,
    pub battery_mv: u16,
    pub download: bool,
    pub gpio3_high: bool,
}
impl Default for Inputs {
    fn default() -> Self {
        Self { mac: [2,0,0,0,0,1], vbus: false, serial_host: false, battery_mv: 3900, download: false, gpio3_high: false }
    }
}

/// PICO-1-N8R8, 40 MHz XTAL. G0 released unless PM1 requests download, G45/G46 pulled down.
/// TRM v1.8 register 6.15. G3 is an explicit sample assumption, bits 0 and 1 are reserved.
pub fn machine(inputs: Inputs) -> (Machine, Shared) {
    machine_with_unit(inputs,Unit::default()).expect("valid K150 reference unit")
}

/// The initial powered machine starts after CHIP_PU release.
pub fn machine_with_unit(inputs: Inputs, unit: Unit) -> Result<(Machine,Shared),&'static str> {
    let clocks = unit.clocks()?;
    let mut bus = SocBus::new(8 << 20, 8 << 20, inputs.mac);
    // IDF v5.5.1 S3 efuse_defs.h and efuse_reg.h, RD_MAC_SPI_SYS_3.PKG_VERSION.
    let wafer = bus.periph.efuse.read(0x50);
    bus.periph.efuse.ram.write(0x50,(wafer & !(7<<21)) | 1<<21); // PICO-1 LGA56
    bus.set_flash_octal(false);
    bus.enable_clocks(clocks);
    // Internal SDA and SCL, 2.2 kΩ to L2 on K150 v0.6.
    bus.periph.gpio.set_board_pull_ups(1<<47 | 1<<48);
    bus.enable_quad_flash_timing(unit.flash);
    bus.set_usb_serial_host(inputs.serial_host && inputs.vbus);
    bus.set_reset_cause(1);
    bus.set_strap(u32::from(!inputs.download) << 3 | u32::from(inputs.gpio3_high) << 5);
    let pm = Pm1::new(inputs.vbus,inputs.battery_mv);
    let rails = Rails::from_pm(&pm);
    let mut imu = Bmi270::default();
    imu.ready_delay_us = unit.imu_ready_us;
    if !pm.l2() { bus.request_reset(1); bus.flash_power(false); }
    let board = Rc::new(RefCell::new(Board {
        pm, imu, unit, rails, pointers:[0;3], release_cpu: None, cold: !rails.l2, boot_low:false,
        lcd: DcsPanel::st7789(), codec: [0;256], now: 0, reset_high: false,
        release: None, long_reset:false, sleep_out: None, ir_gate: false, backlight_pin: false,
        scan: None, irq_drive: None, amp: Amp::default(), violations: Vec::new(), rejected_spi: 0,
    }));
    bus.board = Box::new(Wiring(board.clone(), inputs, wire::Wire::default()));
    bus.attach_board_devices();
    let mut m = Machine::new(inputs.mac,bus);
    m.vq_max = 1;
    m.bb_max = 1;
    Ok((m,board))
}

#[derive(Clone,Copy,PartialEq,Eq)]
struct Rails { l0:bool, l1:bool, l2:bool, lcd:bool, codec:bool, amp:bool }
impl Rails {
    fn from_pm(pm: &Pm1) -> Self {
        let codec = pm.powered && pm.output(2);
        Self { l0:pm.powered,l1:pm.powered && pm.regs[6]&4!=0,l2:pm.l2(),
            lcd:pm.l2() && codec,codec,amp:pm.output(3) }
    }
}

pub struct Board {
    pub pm: Pm1,
    pub imu: Bmi270,
    lcd: DcsPanel,
    codec: [u8;256],
    now: u64,
    reset_high: bool,
    release: Option<u64>,
    long_reset: bool,
    sleep_out: Option<u64>,
    pub ir_gate: bool,
    pub backlight_pin: bool,
    pub amp: Amp,
    scan: Option<u64>,
    irq_drive: Option<bool>,
    unit: Unit,
    pointers: [u8;3],
    rails: Rails,
    release_cpu: Option<u64>,
    cold: bool,
    boot_low: bool,
    pub violations: Vec<&'static str>,
    pub rejected_spi: u64,
}
impl Board {
    pub fn unit(&self) -> Unit { self.unit }
    pub fn display_on(&self) -> bool { self.rails.lcd && self.reset_high && self.lcd.on && !self.lcd.sleeping }
    // Sheet 2: USB feeds Internal_5V via U6. D10 blocks reverse feed to
    // GROVE_5V. J2 pins 6/8 feed daughterboard CN1 pins 5/7 (5V_VBUS).
    pub fn ir_powered(&self) -> bool {
        self.rails.l2 && self.ir_gate && self.pm.out_mv()!=0
    }
    pub fn imu_powered(&self) -> bool { self.rails.l1 }
    pub fn codec_muted(&self) -> bool { !self.rails.codec || self.codec[0x31] & 0x60 != 0 }
    /// LEDC frequency and 16-bit duty at G38, gated by the display rail.
    pub fn backlight(&self, bus: &SocBus) -> Option<(f64,u32)> {
        let p = &bus.periph;
        if !self.rails.lcd || !p.ledc.clock_enabled { return None; }
        let routes = esp_soc::pins::ChipPins::S3.routes(&p.gpio,&p.io_mux);
        if !routes.function(38,1) { return None; }
        p.ledc.output(&p.gpio,38)
    }
    /// Landscape viewport in the 240x320 ST7789 memory. Panel state and illumination are separate.
    pub fn frame(&self) -> Vec<u16> {
        let mut pixels = vec![0; 240*135];
        if self.display_on() {
            for (i,pixel) in pixels.iter_mut().enumerate() {
                let (x,y) = (i % 240, i / 240);
                // Fixed glass. MADCTL already transformed the GRAM write.
                let (c,r) = (186-y,40+x);
                *pixel = self.lcd.gram[r*240+c];
            }
        }
        pixels
    }
    fn next(&self) -> Option<u64> {
        self.pm.next().into_iter().chain(self.scan).chain(self.amp.deadline()).chain(self.release_cpu)
            .chain(if self.rails.l1 { self.imu.deadline() } else { None }).min()
    }
    fn advance(&mut self, now: u64) {
        loop {
            let at = self.next().map_or(now,|d| d.min(now));
            self.now = at;
            self.pm.advance(at);
            self.amp.advance(at);
            if self.rails.l1 { self.imu.advance(at); }
            self.settle(None);
            if self.release_cpu.is_some_and(|d| at>=d) { self.release_cpu = None; }
            if at>=now { break; }
        }
    }
    fn settle(&mut self, pulses: Option<u8>) {
        let old = self.rails;
        let new = Rails::from_pm(&self.pm);
        if old!=new || pulses.is_some() {
            if !new.l0 { self.amp = Amp::default(); self.pointers[0] = 0; }
            else if old.amp!=new.amp || pulses.is_some() { self.amp.drive(self.now,new.amp,pulses); }
            if old.l1!=new.l1 { self.imu.reset_at(self.now); self.pointers[1] = 0; }
            if old.codec && !new.codec { self.codec = [0;256]; self.pointers[2] = 0; }
            if old.lcd && !new.lcd {
                self.lcd = DcsPanel::st7789();
                self.long_reset = false;
                self.release = None;
                self.sleep_out = None;
            }
            if !old.lcd && new.lcd && self.reset_high { self.release = Some(self.now); }
            if old.l2 && !new.l2 {
                self.cold = true;
                self.release_cpu = None;
                self.ir_gate = false;
                self.reset_high = false;
                self.backlight_pin = false;
            } else if !old.l2 && new.l2 {
                self.release_cpu = Some(self.now+self.unit.reset_ticks());
            }
            self.rails = new;
        }
        let mut pins = 0;
        for i in 0..5 {
            let passive = match i {
                0 => true,
                4 if new.l1 => true,
                4 => self.unit.unpowered_int1.unwrap_or_else(|| self.pm.sampled(4)),
                _ => false,
            };
            let driven = if i==4 && new.l1 { self.imu.int1_drive() } else { None };
            let high = match (self.pm.drive(i),driven) {
                (Some(a),Some(b)) => a && b, // low wins a drive conflict
                (_,Some(b)) => b,
                _ => self.pm.level(i).unwrap_or(passive),
            };
            if high { pins |= 1<<i; }
        }
        // Skip idle scan slots. The shutdown wake input uses a separate path.
        self.scan = None;
        let period = u64::from(self.unit.pm_scan_ticks);
        let held = self.pm.sampled(4);
        if new.l2 && period!=0 && held!=(pins&16!=0) {
            let wait = (u64::from(self.unit.pm_scan_phase)+period-self.now%period)%period;
            if wait!=0 {
                self.scan = self.now.checked_add(wait);
                pins ^= 16;
            }
        }
        self.pm.sample(pins);
        if self.pm.l2()!=new.l2 { self.settle(None); }
    }
    fn write_pm(&mut self, reg: u8, value: u8) {
        if reg==0x18 && (value&2!=0 || value&5==5 || value&24==24) {
            self.violations.push("PM1 WAKE needs independent inputs, exclude PYG1 and choose one of 0/2 and 3/4");
        }
        if reg==6 && value&8!=0 && self.pm.grove_in {
            self.violations.push("External Grove supply present: leave PM1 boost disabled and read 5VOUT before enabling");
        }
        self.pm.write(reg,value,self.now);
        let pulses = (reg==0x53 && value&0x9f==0x83).then_some((value>>5)&3);
        self.settle(pulses);
    }
    fn panel_reset(&mut self) {
        // ST7789P3 v1.0 table 8 notes 5–7. Save the mode before reset clears it.
        self.long_reset = !self.lcd.sleeping;
        self.release = None;
        self.sleep_out = None;
        self.lcd.reset();
    }
    fn panel_byte(&mut self, v: u8) {
        // ST7789P3 reset and sleep timings. Report the violation, don't invent a failure mode.
        if !self.lcd.dc {
            let elapsed = self.now.saturating_sub(self.release.unwrap_or(self.now));
            let since = self.sleep_out.map_or(u64::MAX, |t| self.now.saturating_sub(t));
            let ms = CPU_HZ / 1000;
            if elapsed < 5*ms || since < 5*ms { self.violations.push("ST7789 command inside 5 ms recovery"); }
            if v == 1 {
                if since<120*ms { self.violations.push("SWRESET during sleep out sequence"); }
                self.long_reset = self.lcd.sleeping;
                self.release = Some(self.now);
                self.sleep_out = None;
            }
            if v == 0x11 {
                if self.long_reset && elapsed < 120*ms { self.violations.push("SLPOUT before reset recovery"); }
                self.sleep_out = Some(self.now);
            }
            if v == 0x10 && since < 120*ms { self.violations.push("SLPIN within 120 ms of SLPOUT"); }
        }
        self.lcd.byte(v);
    }
}

const ADDRESSES:[u8;3] = [0x6e,0x68,0x18];
struct Wiring(Shared,Inputs,wire::Wire);
impl BoardModel for Wiring {
    fn name(&self) -> &'static str { "StickS3 K150" }
    fn input_levels(&self) -> Vec<(u8,bool)> { vec![(0,!self.1.download && self.0.borrow().pm.boot_low_until.is_none()),(3,self.1.gpio3_high),(FRONT,true),(SIDE,true)] }
    fn advance_to(&mut self, cycle: u64) { self.0.borrow_mut().advance(cycle); }
    fn processor_power(&self) -> ProcessorPower {
        let b = self.0.borrow();
        if !b.pm.l2() { ProcessorPower::Off }
        else if b.release_cpu.is_some() { ProcessorPower::Starting }
        else if b.cold {
            ProcessorPower::ColdStart(u32::from(!self.1.download && b.pm.boot_low_until.is_none())<<3 | u32::from(self.1.gpio3_high)<<5)
        } else { ProcessorPower::Running }
    }
    fn take_reset_request(&mut self) -> bool { self.0.borrow().cold }
    // PYG1_IRQ to G13. PYG BOOT_OUT temporarily pulls down G0.
    fn take_edges(&mut self) -> Vec<esp_soc::board::BoardEdge> {
        let mut b = self.0.borrow_mut();
        let mut edges = Vec::new();
        if self.2.low && !self.2.delivered {
            self.2.delivered = true;
            edges.push(esp_soc::board::BoardEdge { cycle:b.now,pin:47,level:false });
        }
        let low = b.pm.boot_low_until.is_some();
        if low!=b.boot_low {
            b.boot_low = low;
            edges.push(esp_soc::board::BoardEdge { cycle:b.now,pin:0,level:!low && !self.1.download });
        }
        if let Some(level) = b.pm.level(1) {
            if b.irq_drive.replace(level) != Some(level) {
                edges.push(esp_soc::board::BoardEdge { cycle:b.now,pin:13,level });
            }
        }
        edges
    }
    fn released_inputs(&mut self) -> Vec<u8> {
        let mut b = self.0.borrow_mut();
        let mut pins = Vec::new();
        if b.pm.level(1).is_none() && b.irq_drive.take().is_some() { pins.push(13); }
        if !self.2.low && self.2.delivered { self.2.delivered = false; pins.push(47); }
        pins
    }
    fn guest_reset(&mut self, _: u64, _: u32) {
        let mut b = self.0.borrow_mut();
        self.2.reset();
        if b.pm.l2() && b.release_cpu.is_none() { b.cold = false; }
        b.ir_gate = false;
        b.backlight_pin = false;
        b.reset_high = false;
        b.panel_reset();
    }
    fn next_deadline(&self) -> Option<u64> {
        self.0.borrow().next()
    }
    // Clocked S3 already reports pin changes at MMIO issue. Legacy waveform
    // scheduling is mutually exclusive with the independent core timeline.
    fn gpio_waveform_at(&mut self, cycle: u64, routes: esp_soc::pins::PinRoutes<'_>) {
        self.2.drive(&self.0,routes.software_output(47)!=Some(false),routes.software_output(48)!=Some(false));
        let mut b = self.0.borrow_mut();
        let high = |pin| routes.software_output(pin) == Some(true);
        let released = high(21);
        if released && !b.reset_high { b.release = Some(cycle); }
        if !released && b.reset_high { b.panel_reset(); }
        b.reset_high = released;
        b.lcd.dc = high(45);
        b.ir_gate = high(46);
        b.backlight_pin = high(38);
    }
    fn uses_spi_pins(&self) -> bool { true }
    fn spi_transfer_pins(&mut self, _: u8, p: SpiPins, tx: &[u8], n: usize) -> Vec<u8> {
        let mut b = self.0.borrow_mut();
        if p.cs & (1<<41) != 0 && p.sclk & (1<<40) != 0 && p.mosi & (1<<39) != 0 && b.reset_high && b.rails.lcd {
            for &v in tx { b.panel_byte(v); }
        } else { b.rejected_spi += 1; }
        vec![255;n]
    }
    fn i2c_devices(&mut self) -> Vec<(u8,u8,Box<dyn I2cDevice>)> {
        let mut devices = Vec::new();
        for controller in 0..2 {
            for (slot,addr) in ADDRESSES.into_iter().enumerate() {
                let chip = Endpoint { board:self.0.clone(),addr,slot,first:true };
                devices.push((controller,addr,Box::new(chip) as Box<dyn I2cDevice>));
            }
        }
        devices
    }
}
// Two possible bus masters, one register pointer per physical device.
struct Endpoint { board: Shared, addr: u8, slot: usize, first: bool }
impl Endpoint {
    fn powered(&self, b:&Board) -> bool {
        b.pm.l2() && match self.addr { 0x68 => b.rails.l1, 0x18 => b.rails.codec, _ => true }
    }
}
impl I2cDevice for Endpoint {
    fn pins(&self) -> Option<(u8,u8)> { Some((47,48)) }
    fn start(&mut self, read: bool) -> bool {
        self.first = !read;
        let mut b = self.board.borrow_mut();
        if !self.powered(&b) { return false; }
        let now = b.now;
        let reg = b.pointers[self.slot];
        if self.addr==0x68 { b.imu.start(read,reg); }
        self.addr!=0x6e || b.pm.address(now)
    }
    fn write(&mut self, value: u8) -> bool {
        let mut b = self.board.borrow_mut();
        if !self.powered(&b) { return false; }
        if self.first { self.first = false; b.pointers[self.slot] = value; return true; }
        let now = b.now;
        let reg = b.pointers[self.slot];
        if self.addr!=0x68 || reg!=0x5e { b.pointers[self.slot] = reg.wrapping_add(1); }
        match self.addr {
            0x6e => b.write_pm(reg,value),
            0x68 => { b.imu.write(reg,value,now); b.settle(None); }
            _ => b.codec[reg as usize] = value,
        }
        true
    }
    fn stop(&mut self) {
        if self.addr==0x68 { self.board.borrow_mut().imu.start(false,0); }
    }
    fn read(&mut self) -> u8 {
        let mut b = self.board.borrow_mut();
        if !self.powered(&b) { return 255; }
        let now = b.now;
        let reg = b.pointers[self.slot];
        if self.addr!=0x68 || reg!=0x26 { b.pointers[self.slot] = reg.wrapping_add(1); }
        match self.addr {
            0x6e => b.pm.read(reg),
            0x68 => { let v = b.imu.read(reg,now); b.settle(None); v }
            _ => b.codec[reg as usize],
        }
    }
}

#[cfg(test)]
mod probes;
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn supervisor_resets_the_processor_even_in_sleep() {
        use emu_core::Bus as _;
        for sleeping in [false,true] {
            let (mut m,b) = machine(Default::default());
            b.borrow_mut().write_pm(10,1);
            if sleeping {
                m.bus.write32(0x60008018,1<<31).unwrap();
                assert_eq!(m.bus.advance_light_sleep(3*CPU_HZ,false),0);
            } else {
                m.bus.tick(20_000_000);
                m.bus.flush_ticks();
            }
            assert_eq!(m.bus.cycles,CPU_HZ);
            assert!(!m.bus.periph.rtc.light_sleep_requested());
            assert!(m.bus.periph.rtc.sw_reset);
            assert!(!m.bus.advance_power_off(CPU_HZ*3/2).unwrap());
            assert!(m.bus.advance_power_off(2*CPU_HZ).unwrap());
            assert_eq!(m.bus.reboot([0;6]),1);
            assert_eq!(b.borrow().pm.resets,1);
            assert!(!m.bus.periph.rtc.sw_reset);
        }
    }
    #[test]
    fn key_idle_and_watchdog() {
        let (_,shared) = machine(Default::default());
        let mut b = shared.borrow_mut();
        b.pm.power_key(true);
        b.pm.power_key(false);
        assert_eq!(b.pm.read(0x48),0x80);
        assert_eq!(b.pm.read(0x48),0);
        b.write_pm(9,2);
        assert!(!b.pm.address(2*CPU_HZ));
        assert!(b.pm.address(2*CPU_HZ+1));
        b.write_pm(10,3);
        b.advance(2*CPU_HZ);
        b.write_pm(11,0xa5);
        b.advance(4*CPU_HZ);
        assert_eq!(b.pm.resets,0);
        b.write_pm(11,0xff);
        b.advance(5*CPU_HZ);
        assert_eq!(b.pm.resets,1);
        assert_eq!(b.pm.deadline,None);
    }
    #[test]
    fn a_latch_alone_cannot_enable_the_panel_or_codec() {
        let (_,shared) = machine(Default::default());
        let mut b = shared.borrow_mut();
        b.write_pm(0x11,12);
        assert!(!b.pm.output(2));
        b.write_pm(0x10,12);
        assert!(!b.pm.output(2));
        b.write_pm(0x13,0);
        assert!(b.pm.output(2));
        b.advance(CPU_HZ/1000);
        assert_eq!(b.amp.mode,1);
        b.codec[0x31] = 0x60;
        assert!(b.codec_muted());
        b.write_pm(0x16,1<<4);
        assert!(b.pm.output(2),"idle push-pull IRQ sources the enable");
        b.write_pm(0x13,4);
        assert!(!b.pm.output(2));
        assert_eq!(b.amp.mode,1,"U19 supply and PYG3 are independent of the codec");
        assert_eq!(b.codec[0x31],0);
        assert!(!b.display_on());
    }
    #[test]
    fn glass_does_not_rotate_to_undo_the_controller() {
        let (_,shared) = machine(Default::default());
        let mut b = shared.borrow_mut();
        b.write_pm(0x10,4);
        b.write_pm(0x13,0);
        b.write_pm(0x11,4);
        b.reset_high = true;
        for (mode,top,first) in [(0x68,53,0),(0xa8,52,240*135-1)] {
            b.lcd = DcsPanel::st7789();
            for (command,data) in [(0x11,&[][..]),(0x29,&[]),(0x3a,&[0x55]),(0x36,&[mode]),
                (0x2a,&[0,40,0,41]),(0x2b,&[0,top,0,top]),(0x2c,&[0xf8,0,0,0x1f])] {
                b.lcd.dc = false;
                b.lcd.byte(command);
                b.lcd.dc = true;
                for &v in data { b.lcd.byte(v); }
            }
            let view = b.frame();
            assert_eq!(view[first],0xf800);
            assert_eq!(view[if first==0 { 1 } else { first-1 }],31);
        }
    }
    #[test]
    fn pm_gpio_can_drive_and_release_g13() {
        use emu_core::Bus as _;
        let (mut m,b) = machine(Default::default());
        b.borrow_mut().write_pm(0x10,2);
        b.borrow_mut().write_pm(0x13,0);
        for level in [2,0] {
            b.borrow_mut().write_pm(0x11,level);
            assert_eq!(m.bus.read32(0x6000403c).unwrap()>>13&1,u32::from(level>>1));
        }
        b.borrow_mut().write_pm(0x10,0);
        assert_eq!(m.bus.board.released_inputs(),[13]);
    }
    #[test]
    fn independent_regulators_and_boost() {
        let (mut m,shared) = machine(Inputs { vbus:true,..Default::default() });
        let mut endpoint = m.bus.periph.i2c[0].detach(0x68).unwrap();
        assert!(endpoint.start(true));
        shared.borrow_mut().write_pm(6,0x13);
        assert!(!endpoint.start(true));
        shared.borrow_mut().write_pm(6,0x17);
        assert!(endpoint.start(true));
        let mut b = shared.borrow_mut();
        b.ir_gate = true;
        assert!(!b.ir_powered(),"USB alone cannot source the daughterboard via D10");
        b.pm.grove_in = true;
        assert!(b.ir_powered());
        assert_eq!(b.pm.read(4),7);
        b.pm.grove_in = false;
        b.write_pm(6,0x1f);
        assert_eq!(b.pm.read(4),5);
        assert!(b.ir_powered());
    }
    #[test]
    fn rail_gate_and_spi_routing() {
        let (mut m,shared) = machine(Default::default());
        let mut b = shared.borrow_mut();
        b.ir_gate = true;
        assert!(!b.ir_powered());
        b.write_pm(6,0x1f);
        assert!(b.ir_powered());
        b.write_pm(0x10,4);
        b.write_pm(0x13,0);
        b.write_pm(0x11,4);
        drop(b);
        use emu_core::Bus as _;
        m.bus.write32(0x60009004+21*4,1<<12).unwrap();
        m.bus.write32(0x60004020,1<<21).unwrap();
        m.bus.write32(0x60004004,1<<21).unwrap();
        m.bus.write32(0x60004554+21*4,25).unwrap();
        assert!(!shared.borrow().reset_high);
        m.bus.write32(0x60004554+21*4,256).unwrap();
        assert!(shared.borrow().reset_high);
        m.bus.board.advance_to(CPU_HZ/5);
        let mut pins = SpiPins { cs:1<<41, sclk:1<<40,mosi:0,..Default::default() };
        m.bus.board.spi_transfer_pins(3,pins,&[0x11],0);
        assert!(shared.borrow().lcd.sleeping);
        pins.mosi = 1<<39;
        m.bus.board.spi_transfer_pins(3,pins,&[0x11],0);
        assert!(!shared.borrow().lcd.sleeping);
        m.bus.board.spi_transfer_pins(3,pins,&[0x29],0);
        assert!(!shared.borrow().violations.is_empty(),"report a premature command");
    }
}
