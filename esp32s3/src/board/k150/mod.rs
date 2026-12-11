//! M5Stack StickS3 K150, schematic v0.6 sheets 1–4. Physical inputs are independent of the guest.
mod audio;
pub use audio::Amp;
mod imu;
mod power;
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
    let mut bus = SocBus::new(8 << 20, 8 << 20, inputs.mac);
    bus.set_flash_octal(false);
    bus.enable_clocks(Default::default());
    bus.enable_quad_flash_timing(crate::bus::FlashTiming::TYPICAL);
    bus.set_usb_serial_host(inputs.serial_host && inputs.vbus);
    bus.set_reset_cause(1);
    bus.set_strap(u32::from(!inputs.download) << 3 | u32::from(inputs.gpio3_high) << 5);
    let board = Rc::new(RefCell::new(Board {
        pm: Pm1::new(inputs.vbus,inputs.battery_mv), imu: Bmi270::default(),
        lcd: DcsPanel::st7789(), codec: [0;256], now: 0, reset_high: false,
        release: None, sleep_out: None, ir_gate: false, backlight_pin: false,
        irq_drive: None, amp: Amp::default(), reset_pending: false, violations: Vec::new(), rejected_spi: 0,
    }));
    bus.board = Box::new(Wiring(board.clone(), inputs));
    bus.attach_board_devices();
    let mut m = Machine::new(inputs.mac,bus);
    m.vq_max = 1;
    m.bb_max = 1;
    (m,board)
}

pub struct Board {
    pub pm: Pm1,
    pub imu: Bmi270,
    lcd: DcsPanel,
    codec: [u8;256],
    now: u64,
    reset_high: bool,
    release: Option<u64>,
    sleep_out: Option<u64>,
    pub ir_gate: bool,
    pub backlight_pin: bool,
    pub amp: Amp,
    irq_drive: Option<bool>,
    reset_pending: bool,
    pub violations: Vec<&'static str>,
    pub rejected_spi: u64,
}
impl Board {
    pub fn display_on(&self) -> bool { self.pm.output(2) && self.reset_high && self.lcd.on && !self.lcd.sleeping }
    // Sheet 2: USB feeds Internal_5V via U6. D10 blocks reverse feed to
    // GROVE_5V. J2.5 carries GROVE_5V to the daughterboard (5V_VBUS).
    pub fn ir_powered(&self) -> bool {
        self.ir_gate && (self.pm.grove_in || (self.pm.regs[6]&8 != 0 && (self.pm.vbus || self.pm.battery_mv != 0)))
    }
    pub fn imu_powered(&self) -> bool { self.pm.regs[6]&4 != 0 }
    pub fn codec_muted(&self) -> bool { !self.pm.output(2) || self.codec[0x31] & 0x60 != 0 }
    /// LEDC frequency and 16-bit duty at G38, gated by the display rail.
    pub fn backlight(&self, bus: &SocBus) -> Option<(f64,u32)> {
        let p = &bus.periph;
        if !self.pm.output(2) || !p.ledc.clock_enabled { return None; }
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
    fn advance(&mut self, now: u64) {
        self.now = now;
        let rail = self.pm.output(2);
        let before = self.pm.resets;
        self.pm.advance(now);
        self.reset_pending |= self.pm.resets != before;
        self.amp.advance(now);
        if self.pm.resets != before { self.amp.drive(now,self.pm.output(3),None); }
        if rail && !self.pm.output(2) { self.drop_rail(); }
        if self.imu_powered() { self.imu.advance(now); }
    }
    fn drop_rail(&mut self) {
        self.lcd = DcsPanel::st7789();
        self.codec = [0;256];
        self.amp = Amp::default();
        self.release = None;
        self.sleep_out = None;
    }
    fn write_pm(&mut self, reg: u8, value: u8) {
        let rail = self.pm.output(2);
        let imu = self.imu_powered();
        self.pm.write(reg,value,self.now);
        if imu != self.imu_powered() { self.imu.reset_at(self.now); }
        if reg==6 && value&2==0 { self.violations.push("unsupported PM1 L2 shutdown"); }
        if reg==12 && value>>4==10 { self.violations.push("unsupported PM1 system command"); }
        if rail && !self.pm.output(2) { self.drop_rail(); }
        if self.pm.output(2) && matches!(reg,0x10 | 0x11 | 0x13 | 0x16 | 0x53) {
            let pulses = (reg==0x53 && value&0x9f==0x83).then_some((value>>5)&3);
            self.amp.drive(self.now,self.pm.output(3),pulses);
        }
    }
    fn panel_byte(&mut self, v: u8) {
        // ST7789P3 reset and sleep timings. Report the violation, don't invent a failure mode.
        if !self.lcd.dc {
            let elapsed = self.now.saturating_sub(self.release.unwrap_or(self.now));
            let since = self.sleep_out.map_or(u64::MAX, |t| self.now.saturating_sub(t));
            let ms = CPU_HZ / 1000;
            if elapsed < 5*ms || since < 5*ms { self.violations.push("ST7789 command inside 5 ms recovery"); }
            if v == 0x11 {
                if elapsed < 120*ms { self.violations.push("SLPOUT before reset recovery"); }
                self.sleep_out = Some(self.now);
            }
            if v == 0x10 && since < 120*ms { self.violations.push("SLPIN within 120 ms of SLPOUT"); }
        }
        self.lcd.byte(v);
    }
}

struct Wiring(Shared,Inputs);
impl BoardModel for Wiring {
    fn name(&self) -> &'static str { "StickS3 K150" }
    fn input_levels(&self) -> Vec<(u8,bool)> { vec![(0,!self.1.download),(3,self.1.gpio3_high),(FRONT,true),(SIDE,true)] }
    fn advance_to(&mut self, cycle: u64) { self.0.borrow_mut().advance(cycle); }
    fn take_reset_request(&mut self) -> bool { std::mem::take(&mut self.0.borrow_mut().reset_pending) }
    // PYG1_IRQ to G13. Plain GPIO mode, including open-drain release.
    fn take_edges(&mut self) -> Vec<esp_soc::board::BoardEdge> {
        let mut b = self.0.borrow_mut();
        if let Some(level) = b.pm.drive(1) {
            if b.irq_drive.replace(level) != Some(level) {
                return vec![esp_soc::board::BoardEdge { cycle:b.now,pin:13,level }];
            }
        }
        Vec::new()
    }
    fn released_inputs(&mut self) -> Vec<u8> {
        let mut b = self.0.borrow_mut();
        if b.pm.drive(1).is_none() && b.irq_drive.take().is_some() { vec![13] } else { Vec::new() }
    }
    fn guest_reset(&mut self, _: u64, _: u32) {
        let mut b = self.0.borrow_mut();
        b.ir_gate = false;
        b.backlight_pin = false;
        b.reset_high = false;
        b.release = None;
        b.sleep_out = None;
        b.lcd.reset();
    }
    fn next_deadline(&self) -> Option<u64> {
        let b = self.0.borrow();
        b.pm.deadline.into_iter().chain(b.amp.deadline()).min()
    }
    fn gpio_waveform_at(&mut self, cycle: u64, routes: esp_soc::pins::PinRoutes<'_>) {
        let mut b = self.0.borrow_mut();
        let high = |pin| routes.software_output(pin) == Some(true);
        let released = high(21);
        if released && !b.reset_high { b.release = Some(cycle); }
        if !released && b.reset_high { b.lcd.reset(); b.release = None; b.sleep_out = None; }
        b.reset_high = released;
        b.lcd.dc = high(45);
        b.ir_gate = high(46);
        b.backlight_pin = high(38);
    }
    fn uses_spi_pins(&self) -> bool { true }
    fn spi_transfer_pins(&mut self, _: u8, p: SpiPins, tx: &[u8], n: usize) -> Vec<u8> {
        let mut b = self.0.borrow_mut();
        if p.cs & (1<<41) != 0 && p.sclk & (1<<40) != 0 && p.mosi & (1<<39) != 0 && b.reset_high && b.pm.output(2) {
            for &v in tx { b.panel_byte(v); }
        } else { b.rejected_spi += 1; }
        vec![255;n]
    }
    fn i2c_devices(&mut self) -> Vec<(u8,u8,Box<dyn I2cDevice>)> {
        let mut devices = Vec::new();
        for controller in 0..2 {
            for addr in [0x6e,0x68,0x18] {
                let chip = Endpoint { board: self.0.clone(), addr, reg: 0, first: true, start: 0 };
                devices.push((controller,addr,Box::new(chip) as Box<dyn I2cDevice>));
            }
        }
        devices
    }
}
struct Endpoint { board: Shared, addr: u8, reg: u8, first: bool, start: u64 }
impl I2cDevice for Endpoint {
    fn pins(&self) -> Option<(u8,u8)> { Some((47,48)) }
    fn start(&mut self, read: bool) -> bool {
        self.first = !read;
        let mut b = self.board.borrow_mut();
        self.start = b.now;
        if self.addr == 0x68 { b.imu.start(read,self.reg); }
        match self.addr { 0x6e => b.pm.address(self.start), 0x18 => b.pm.output(2), 0x68 => b.imu_powered(), _ => false }
    }
    fn write(&mut self, value: u8) -> bool {
        if self.first { self.first = false; self.reg = value; return true; }
        let mut b = self.board.borrow_mut();
        let now = b.now;
        match self.addr {
            0x6e => b.write_pm(self.reg,value),
            0x68 => b.imu.write(self.reg,value,now),
            _ => b.codec[self.reg as usize] = value,
        }
        if self.addr != 0x68 || self.reg != 0x5e { self.reg = self.reg.wrapping_add(1); }
        true
    }
    fn stop(&mut self) {
        if self.addr == 0x68 { self.board.borrow_mut().imu.start(false,0); }
    }
    fn read(&mut self) -> u8 {
        let mut b = self.board.borrow_mut();
        let reg = self.reg;
        if self.addr != 0x68 || reg != 0x26 { self.reg = self.reg.wrapping_add(1); }
        match self.addr { 0x6e => b.pm.read(reg), 0x68 => b.imu.read(reg,self.start), _ => b.codec[reg as usize] }
    }
}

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
        assert!(!b.pm.output(2));
        assert_eq!(b.amp.mode,0);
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
