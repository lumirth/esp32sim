# K150 power and interface experiments

## Predictions before changing the board at 1a7efd64

These checks use the [K150 schematic, v0.6, sheets 1–4](https://m5stack-doc.oss-cn-shenzhen.aliyuncs.com/1207/K150_Stick_S3_PRJ_V0.6_20251111_2025_11_17_16_10_24.pdf),
[M5PM1 v1.9, tables 3–4 and §§IV–VI](https://m5stack-doc.oss-cn-shenzhen.aliyuncs.com/1207/M5PM1_Datasheet_EN.pdf),
[PICO-1 table 3-4](https://www.espressif.com/sites/default/files/documentation/esp32-s3-pico-1_datasheet_en.pdf)
and [BMI270 rev 1.6 §§4.6.6, 4.9, 5.2](https://www.bosch-sensortec.com/media/boschsensortec/downloads/datasheets/bst-bmi270-ds000.pdf).
[M5Unified at fb20bf98](https://github.com/m5stack/M5Unified/blob/fb20bf98cf73416bf15e004cd4b2237972900f7d/src/utility/power/M5PM1_Class.inl#L255-L280)
clears a flag by writing zero to that bit.

- U2 removal stops the processor, resets volatile state and removes U5 input.
  PM1 on L0 can still count seconds. Hold PYG2 and L1 through power-off.
  The LCD must lose state, U1 can keep the codec alive and U4 can keep
  the sensor running. Dropping PYG2 alone must leave U19 on PYG3 alone.
- A wrong key cannot command a reset. Reset clears HOLD, spends 500 ms
  off and then needs CHIP_PU to rise. R40 and C50 give a nominal 10 ms
  time constant. Download must sample G0 low even if later released.
  An ESP reset alone must leave the external supervisor alone.
- With IRQ multiplexed to PYG1 and an S3 pull-up on G13, a change at
  PYG4 can wake light sleep. Mask, clear and remove the route separately.
  A disabled or unpowered sensor cannot produce conversions. At 100 Hz
  a mapped non-latched data-ready pulse lasts 156.25 µs every 10 ms.
  Separately test a held L1 and a falling edge waking L2 through PM1.
- Ideal passive charging from ground reaches half supply at RC ln(2).
  Doubling total capacitance doubles delay. An opposing current can
  prevent a transition. A reset must never select a different specimen.
- With peripherals active together, observe control-bus completion,
  pixel traffic, audio clock, motion, host frames and G46 independently.
  Disconnect one route at a time. A load must still cost simulated time
  even when display and sound output are never rendered.
