//! EX276. ESP-IDF v5.5.1 ESP32-S3 gdma_reg.h, spi_reg.h, system_reg.h,
//! interrupt_core0_reg.h. Register drives at a selected CPU/APB of 80 MHz.
use emu_core::Bus;
use esp_soc::SocBus as _;
use esp32s3::{Machine, service::{Profile,attach}, timeline::Timeline};
use std::{cell::RefCell, rc::Rc};

const SYS: u32 = 0x600c0000;
const SPI: u32 = 0x60025000;
const DMA: u32 = 0x6003f000;
const DESC: u32 = 0x3fc90100;
const BUF: u32 = DESC+64;
const START: u32 = 1<<24;
const DONE: u32 = 1<<12;

#[derive(Default,Clone)]
struct Device(Rc<RefCell<Vec<Vec<u8>>>>);
impl esp_soc::board::BoardModel for Device {
    fn name(&self) -> &'static str { "SPI probe" }
    fn spi_transfer(&mut self, host: u8, tx: &[u8], rx: usize) -> Vec<u8> {
        assert_eq!(host,3);
        self.0.borrow_mut().push(tx.to_vec());
        (0..rx).map(|n| (n as u8).wrapping_add(1)).collect()
    }
}

fn link(tx: bool, len: u32, p: Profile) -> (Machine,Device) {
    let mut m = esp32s3::machine([0;6]);
    let d = Device::default();
    m.bus.board = Box::new(d.clone());
    m.bus.enable_clocks(Default::default());
    attach(&mut m,p).unwrap();
    let b = &mut m.bus;
    let channel = if tx {DMA+0x60} else {DMA};
    let dw = if tx {0xc0000000 | len<<12 | len} else {0x80000000 | len};
    for (a,v) in [(SYS+0x1c,64),(SYS+0x24,0),(SYS+0x60,1<<10),(SPI+0xe8,6),(SPI+0x0c,1<<12),
        (SPI+0x10,if tx {1<<27} else {1<<28}),(SPI+0x1c,len*8-1),
        (SPI+0x30,if tx {1<<28} else {1<<27}),(SPI+0x34,DONE),
        (DESC,dw),(DESC+4,BUF),(DESC+8,0),(channel+0x48,1),
        (channel,if tx {4} else {0}),(channel+4,1<<12),(channel+0x10,2),
        (channel+0x20,(DESC&0xfffff) | if tx {1<<21} else {1<<22})] {
        b.write32(a,v).unwrap();
    }
    (m,d)
}

fn step(m: &mut Machine,n: u32,split: bool) {
    if split { for _ in 0..n { m.bus.tick(1); m.bus.flush_ticks(); } }
    else { m.bus.tick(n); m.bus.flush_ticks(); }
    m.bus.refresh_irq();
}

#[test]
fn overwrite_after_first_read_and_observe_irq_at_push_or_pop() {
    for split in [false,true] {
        for pop in [false,true] {
            let (mut m,d) = link(true,8,Profile::payload_only());
            let b = &mut m.bus;
            b.write32(0x600c2000+71*4,9).unwrap();
            b.write32(0x600c2000+22*4,5).unwrap();
            b.write32(DMA+0x60,if pop {12} else {4}).unwrap();
            b.write32(BUF,0x04030201).unwrap();
            b.write32(SPI,START).unwrap();
            assert_eq!(b.observations().unwrap().tx_read,0);
            step(&mut m,1,split);
            let b = &mut m.bus;
            assert_eq!(b.read32(DMA+0x78).unwrap()>>18,4);
            assert_eq!(b.read32(DESC).unwrap()>>31,1);
            b.write32(BUF,0).unwrap();
            b.write32(BUF+4,0x08070605).unwrap();
            step(&mut m,1,split);
            assert_eq!(m.bus.read32(DESC).unwrap()>>31,0);
            assert_eq!(m.bus.periph.cpu_lines_both().0 & 0x220,if pop {0} else {0x200});
            assert_eq!(m.bus.read32(DMA+0x68).unwrap(),if pop {1} else {3});
            m.bus.write32(DMA+0x74,3).unwrap();
            step(&mut m,126,split);
            assert!(d.0.borrow().is_empty());
            assert_eq!(m.bus.observations().unwrap().occupancy,1);
            assert_eq!(m.bus.periph.cpu_lines_both().0 & 0x220,0);
            step(&mut m,1,split);
            assert_eq!(m.bus.read32(DMA+0x68).unwrap(),if pop {10} else {8});
            assert_eq!(m.bus.periph.cpu_lines_both().0 & 0x220,if pop {0x220} else {0x20});
            assert_eq!(*d.0.borrow(),[vec![1,2,3,4,5,6,7,8]]);
        }
    }
}

#[test]
fn receive_bytes_precede_final_owner_and_eof() {
    for split in [false,true] {
        let (mut m,d) = link(false,7,Profile::payload_only());
        m.bus.write32(SPI,START).unwrap();
        step(&mut m,64,split);
        assert_eq!(m.bus.read32(BUF).unwrap(),0);
        assert_eq!(m.bus.read32(DMA+0x18).unwrap()>>6,4);
        step(&mut m,1,split);
        assert_eq!(m.bus.read32(BUF).unwrap(),0x04030201);
        step(&mut m,47,split);
        assert_eq!(m.bus.read32(SPI+0x3c).unwrap(),DONE);
        assert_eq!(m.bus.read32(DESC).unwrap()>>31,1);
        assert_eq!(m.bus.read32(DMA+8).unwrap(),0);
        step(&mut m,1,split);
        assert_eq!(m.bus.read32(BUF+4).unwrap(),0x070605);
        assert_eq!(m.bus.read32(DESC).unwrap(),0x40007007);
        assert_eq!(m.bus.read32(DMA+8).unwrap(),3);
        assert_eq!(d.0.borrow().len(),1);
    }
}

#[test]
fn stop_or_reset_does_not_publish_an_inflight_beat() {
    for tx in [false,true] {
        for reset in [0,1,2] {
            let (mut m,d) = link(tx,8,Profile::payload_only());
            m.bus.write32(SPI,START).unwrap();
            step(&mut m,if tx {1} else {128},false);
            let channel = if tx {DMA+0x60} else {DMA};
            let (reg,value) = match reset {
                0 => (SYS+0x20,1<<16),
                1 => (channel,1),
                _ => (channel+0x20,if tx {1<<20} else {1<<21}),
            };
            m.bus.write32(reg,value).unwrap();
            step(&mut m,200,false);
            assert_eq!(m.bus.read32(DESC).unwrap()>>31,1);
            assert_eq!(m.bus.read32(channel+8).unwrap(),0);
            assert_eq!(m.bus.read32(BUF+4).unwrap(),0);
            if tx { assert!(d.0.borrow().is_empty()); }
            else { assert_eq!(m.bus.read32(BUF).unwrap(),0x04030201); }
        }
    }
}

#[test]
fn exact_overrun_boundary_depends_on_event_order() {
    for delay in [7919,7920,7921] {
        for wire_first in [true,false] {
            let mut p = Profile { wire_first, ..Profile::payload_only() };
            p.memory.internal.cycles_per_beat = delay;
            let (mut m,_) = link(false,169,p);
            m.bus.write32(SPI,START).unwrap();
            step(&mut m,169*16+1,false);
            let lost = delay > 7920 || delay == 7920 && wire_first;
            let s = m.bus.observations().unwrap();
            assert_eq!((s.high_water,s.lost),(168,u64::from(lost)));
            assert_eq!(s.rx_written,if lost {0} else {4});
            assert_eq!(m.bus.read32(DMA+8).unwrap(),if lost {1<<8} else {0});
            assert_eq!(m.bus.read32(SPI+0x3c).unwrap(),if lost {1<<17} else {DONE});
            assert_eq!(m.bus.read32(DESC).unwrap()>>31,1);
        }
    }
}

#[test]
fn flash_execution_competes_with_psram_bursts() {
    for contention in [true,false] {
        let mut p = Profile::payload_only();
        p.memory.contention = contention;
        let (mut m,d) = link(true,32,p);
        m.bus.flash[..3].copy_from_slice(&[6,255,255]); // j .
        m.cores[0].pc = 0x42000000;
        for (reg,v) in [(0x600c4060,9),(0x600c4064,0),(0x600c5000,0),(0x600c5004,0x8000),
            (DESC+4,0x3c010000),(DMA+0x60,4|32),(SPI,START)] {
            m.bus.write32(reg,v).unwrap();
        }
        let mut time = Timeline::default();
        time.run_to(&mut m,48).unwrap();
        let s = m.bus.observations().unwrap();
        assert_eq!(s.fills,[0,1]);
        assert_eq!((s.cpu_wait_ticks[0],s.dma_wait_ticks),if contention {(24,192)} else {(0,0)});
        assert_eq!(s.tx_read,if contention {16} else {32});
        m.bus.write32(0x3c010010,0x55).unwrap();
        time.run_to(&mut m,1560).unwrap();
        assert_eq!(d.0.borrow()[0][16],if contention {0x55} else {0});
    }
}

#[test]
fn gates_and_clock_changes_preserve_progress() {
    let (mut m,d) = link(true,8,Profile::payload_only());
    m.bus.write32(SYS+0x1c,0).unwrap();
    m.bus.write32(SPI,START).unwrap();
    step(&mut m,64,false);
    assert_eq!(m.bus.observations().unwrap().tx_read,0);
    m.bus.write32(SYS+0x1c,64).unwrap();
    step(&mut m,9,false);
    m.bus.write32(SPI+0xe8,4).unwrap();
    step(&mut m,80,false);
    assert_eq!(m.bus.observations().unwrap().shifted,0);
    m.bus.write32(SYS+0x60,0).unwrap();
    m.bus.write32(SPI+0xe8,6).unwrap();
    step(&mut m,119,false);
    assert!(d.0.borrow().is_empty());
    step(&mut m,1,false);
    assert_eq!(d.0.borrow().len(),1);
    assert_eq!(m.bus.cycles,153*3+120*6);
}

#[test]
fn prefetched_tail_survives_another_phase_and_memory_overwrite() {
    let (mut m,d) = link(true,8,Profile::payload_only());
    m.bus.write32(BUF+4,0x04030201).unwrap();
    m.bus.write32(SPI+0x1c,31).unwrap();
    m.bus.write32(SPI,START).unwrap();
    step(&mut m,65,false);
    assert_eq!(m.bus.observations().unwrap().occupancy,4);
    m.bus.write32(BUF+4,0).unwrap();
    m.bus.write32(SPI,START).unwrap();
    step(&mut m,64,false);
    assert_eq!(*d.0.borrow(),[vec![0;4],vec![1,2,3,4]]);
    assert_eq!(m.bus.observations().unwrap().tx_read,8);
}

#[test]
fn starvation_descriptor_errors_and_unmodelled_modes_are_distinct() {
    let mut p = Profile::payload_only();
    p.memory.internal.latency = 300;
    let (mut m,d) = link(true,8,p);
    m.bus.write32(SPI,START).unwrap();
    step(&mut m,181,false);
    assert_eq!(m.bus.read32(DMA+0x68).unwrap(),1<<7);
    assert_eq!(m.bus.read32(SPI+0x3c).unwrap(),1<<18);
    assert_eq!(m.bus.observations().unwrap().lost,1);
    assert!(d.0.borrow().is_empty());
    for (reg,v) in [(DESC,0x40008008),(DESC+4,SPI),(DESC,0xc0000000)] {
        let (mut m,_) = link(true,8,Profile::payload_only());
        m.bus.write32(reg,v).unwrap();
        m.bus.write32(SPI,START).unwrap();
        assert_eq!(m.bus.read32(DMA+0x68).unwrap(),4);
        assert!(m.bus.spi3_dma_fault.is_some());
        assert_eq!(m.bus.observations().unwrap().tx_read,0);
    }
    let (mut m,_) = link(true,8,Profile::payload_only());
    m.bus.write32(SPI+0x1c,6).unwrap();
    m.bus.write32(SPI,START).unwrap();
    assert!(m.bus.observations().unwrap().unsupported.unwrap().contains("byte-aligned"));
    assert_eq!(m.bus.read32(SPI+0x3c).unwrap(),0);
}

fn copy(m: &mut Machine,ch: u32,pri: u32) -> u32 {
    let base = DMA+0xc0*ch;
    let src = DESC+0x100*ch;
    let dst = src+16;
    let input = src+32;
    let output = input+16;
    for (reg,v) in [(src,0xc0008008),(src+4,input),(src+8,0),
        (dst,0x80000008),(dst+4,output),(dst+8,0),(input,ch),(input+4,ch+16),
        (base+0x60,4),(base,16),(base+0xa4,pri),(base+0x44,pri),
        (base+0x80,(src&0xfffff)|1<<21),(base+0x20,(dst&0xfffff)|1<<22)] {
        m.bus.write32(reg,v).unwrap();
    }
    output
}

#[test]
fn simultaneous_copy_channels_use_priority_then_round_robin() {
    for (a,b) in [(0,9),(9,0),(4,4)] {
        let (mut m,_) = link(true,8,Profile::payload_only());
        m.bus.write32(SYS+0x1c,0).unwrap();
        let first = copy(&mut m,1,a);
        let second = copy(&mut m,2,b);
        m.bus.write32(SYS+0x1c,64).unwrap();
        step(&mut m,4,false);
        let pair = |m: &mut Machine,p| (m.bus.read32(p).unwrap(),m.bus.read32(p+4).unwrap());
        assert_eq!(pair(&mut m,first),if a > b {(1,17)} else if a == b {(1,0)} else {(0,0)});
        assert_eq!(pair(&mut m,second),if b > a {(2,18)} else if a == b {(2,0)} else {(0,0)});
        step(&mut m,4,true);
        assert_eq!(pair(&mut m,first),(1,17));
        assert_eq!(pair(&mut m,second),(2,18));
        for ch in [1,2] {
            assert_eq!(m.bus.read32(DMA+ch*0xc0+8).unwrap(),3);
            assert_eq!(m.bus.read32(DESC+ch*0x100+16).unwrap(),0x40008008);
        }
    }
}

#[test]
fn granted_copy_read_survives_priority_change_and_cpu_divider() {
    let (mut m,_) = link(true,8,Profile::payload_only());
    let dst = copy(&mut m,1,0); // a read has already won the port
    m.bus.write32(DMA+0xa4,9).unwrap();
    m.bus.write32(SPI,START).unwrap();
    step(&mut m,1,false);
    assert_eq!(m.bus.observations().unwrap().tx_read,0);
    m.bus.write32(DESC+0x120,99).unwrap(); // the staged read must be preserved
    m.bus.write32(SYS+0x60,0).unwrap();
    step(&mut m,1,false); // two more grants at three reference ticks each
    assert_eq!(m.bus.observations().unwrap().tx_read,8);
    assert_eq!(m.bus.read32(dst).unwrap(),0);
    step(&mut m,1,false);
    assert_eq!(m.bus.read32(dst).unwrap(),1);
    assert_eq!(m.bus.read32(dst+4).unwrap(),0);
    step(&mut m,1,false);
    assert_eq!(m.bus.read32(dst+4).unwrap(),17);
}
