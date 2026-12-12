//! S3 TRM v1.8 §§1.5.2.2, 1.8.16. ESP-IDF v5.5.1 gpio_sig_map.h,
//! gpio_reg.h, io_mux_reg.h and system_reg.h. Independent of any application.
use emu_core::{Bus, CostModel, ExecutionFacts, LifecycleFacts};
use esp32s3::timeline::Timeline;
use esp_soc::SocBus as _;
struct Issue;
impl CostModel for Issue {
    fn lifecycle(&mut self, _: &LifecycleFacts) -> Result<(), String> {
        Ok(())
    }
    fn cycles(&mut self, f: &ExecutionFacts<'_>) -> Result<u32, String> {
        assert_eq!(
            f.accesses.len(),
            1,
            "Dedicated reads have a fetch and no data MMIO"
        );
        Ok(1)
    }
}

#[test]
fn separate_ports_inversion_constants_and_matrix_enable() {
    let mut m = esp32s3::machine([0; 6]);
    for (signal, sel) in [
        (221, 0xb8),
        (222, 0xbc),
        (223, 0xfc),
        (224, 0x38),
        (228, 0xb8),
        (129, 0xbc),
        (130, 0xb8),
        (252, 0xb8),
        (54, 0xb8),
    ] {
        m.bus.write32(0x60004154 + signal * 4, sel).unwrap();
    }
    assert_eq!(m.bus.dedicated_gpio_in(m.cores[0].prid), Some(0x85));
    assert_eq!(m.bus.dedicated_gpio_in(m.cores[1].prid), Some(0x8a));
}

#[test]
fn dedicated_reads_follow_sampled_input_at_issue() {
    for priced in [false, true] {
        let (mut m, _) = esp32s3::board::k150::machine(Default::default());
        let mut t = if priced {
            m.set_cost_model(Box::new(Issue)).unwrap();
            Timeline::default()
        } else {
            Timeline::batched(&mut m, 1, 1).unwrap()
        };
        m.bus.write32(0x600c0060, 0).unwrap(); // 40 MHz
        m.bus.write32(0x60009018, 0x1200).unwrap();
        m.bus.write32(0x60004154 + 221 * 4, 0x85).unwrap();
        m.bus.write32(0x60004154 + 224 * 4, 0xc5).unwrap();
        m.bus.gpio_set_input(5, false);
        m.bus.schedule_gpio(10, 5, Some(true)).unwrap();
        m.bus.schedule_gpio(17, 5, Some(false)).unwrap();
        let mut code = Vec::new();
        for ar in 4..8 {
            m.cores[0].set_ar(ar, u32::MAX);
            code.extend([4 | (ar << 4), 8, 0x65]); // ee.get_gpio_in
        }
        code.extend([6, 255, 255]);
        m.bus.load_bytes(0x40380000, &code).unwrap();
        m.cores[0].pc = 0x40380000;
        t.run_to(&mut m, 24).unwrap();
        assert_eq!(
            [4, 5, 6, 7].map(|i| m.cores[0].get_ar(i)),
            [8, 8, 1, 8],
            "Check zero extension and sample at each CPU issue"
        );
    }
}
