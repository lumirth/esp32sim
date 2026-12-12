//! K150 SDA/SCL under GPIO control. NXP UM10204 rev. 7 §§3.1.3–10.
//! Single master, 7-bit addresses. GPIO instruction timing sets the wire rate.
use super::{Endpoint,Shared,ADDRESSES};
use esp_periph::i2c::I2cDevice;

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Receive,
    Ack(bool),
    Send,
    Reply,
}

#[derive(Default)]
pub(super) struct Wire {
    sda:bool, scl:bool,
    pub low:bool, pub delivered:bool,
    chip:Option<Endpoint>,
    phase:Phase, bits:u8, byte:u8,
}
impl Wire {
    pub fn reset(&mut self) { *self = Self { delivered:self.delivered,..Self::default() }; }
    fn receive(&mut self, board:&Shared) -> bool {
        if let Some(chip) = &mut self.chip { return chip.write(self.byte); }
        let addr = self.byte>>1;
        let Some(slot) = ADDRESSES.iter().position(|&a| a==addr) else { return false };
        let mut chip = Endpoint { board:board.clone(),addr,slot,first:true };
        if !chip.start(self.byte&1!=0) { return false; }
        self.chip = Some(chip);
        true
    }
    fn read(&mut self) {
        if let Some(chip) = &mut self.chip {
            self.byte = chip.read();
            self.phase = Phase::Send;
            self.low = self.byte&128==0;
        }
    }
    pub fn drive(&mut self, board:&Shared, sda:bool, scl:bool) {
        use Phase::*;
        let (old_data,old_clock) = (self.sda,self.scl);
        (self.sda,self.scl) = (sda,scl);
        if old_clock==scl {
            if scl && sda!=old_data && !self.low {
                if sda {
                    if let Some(mut chip) = self.chip.take() { chip.stop(); }
                    self.phase = Idle;
                } else {
                    self.chip = None;
                    self.phase = Receive;
                }
                self.bits = 0;
                self.byte = 0;
            }
            return;
        }
        if scl {
            match self.phase {
                Receive => { self.byte = self.byte<<1 | u8::from(sda); self.bits += 1; }
                Send => self.bits += 1,
                Reply => self.byte = u8::from(sda),
                _ => {}
            }
        } else {
            // Change the device's drive only while the clock is low.
            self.low = false;
            match self.phase {
                Receive if self.bits==8 => {
                    let read = self.chip.is_none() && self.byte&1!=0;
                    self.low = self.receive(board);
                    self.phase = if self.low { Ack(read) } else { Idle };
                    self.bits = 0;
                    self.byte = 0;
                }
                Ack(true) => self.read(),
                Ack(false) => self.phase = Receive,
                Send if self.bits==8 => { self.phase = Reply; self.bits = 0; }
                Send => self.low = self.byte&(128>>self.bits)==0,
                Reply if self.byte==0 => self.read(),
                Reply => self.phase = Idle,
                _ => {}
            }
        }
    }
}
