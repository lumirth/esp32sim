# EX279 · Independent K150 board challenge

## Predictions at aaf9fa17

EX274 exercised FreeRTOS locks. EX275–278 used controlled instructions,
register transactions and external signals. Here one compiled guest must
drive the simultaneous transactions and report what it received. Compare
the reports against board observations. Use the same ROM and K150 wiring
for unrelated programs. Do not tune devices to get past a boot.

- [ESP-IDF v5.5.1](https://github.com/espressif/esp-idf/tree/fcae32885b0296b32044cb99ecbdc50d98dddb83/examples/peripherals/gpio/generic_gpio)
  generic_gpio (Apache-2.0) sets G4 to either edge and G5 to rising.
  Hold both low before boot and change both at the same time after cnt 0.
  With long holds expect one report per rise on both and one per fall
  on G4 alone. Within ISR latency the level at the read may already
  differ and more than one event can share a status bit.
- [sticky](https://github.com/martinciu/sticky/tree/5fa42378ea73b6448d697cd651f27c885a8c034b)
  (MIT) r1_hello should leave a gold background with black text. Its
  mic_speaker_demo should animate a VU display and use the microphone.
  The current board lacks an acoustic input model. A rendered frame or
  advancing audio clocks cannot validate samples. Look for the first
  unsupported operation. Record partial results even on failure.
- [M5StickS3_Demo](https://github.com/mongonta0716/M5StickS3_Demo/tree/0c41cd8124b3c537ccd524024d9604a453adaac7)
  (MIT) uses the same PlatformIO platform and unpinned M5 libraries.
  Prefer the more easily distinguished outputs of the two smaller
  programs. M5PM1 315d2899 (MIT) has a separate power oracle in EX278.
- In the mixed test, expect matching flash bytes on an erased scratch
  page, visible SPI DMA pixel data, advancing I²S frames and six bytes
  per stored BMI270 acceleration sample. Measure overlap while the
  CPU clocks change. Count a known train at G5 independently of CPU
  interrupt delivery. Long pulses above threshold should all reach PCNT.
  A wrong input route should lose them. An overlong sensor startup should
  prevent successful initialization. No fixed instruction cost guarantees
  ISR service.
- In short tests, collide GPIO edges and fill a finite buffer. Check
  each side of the boundary. Compare streams, counters and IRQ status.
  Use one changed input or fault per counterexample. Time cold boots
  separately from short tests and report only simulated conclusions.
