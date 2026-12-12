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

### Follow-up predictions

Both sticky builds reached idle with no SPI in four simulated seconds.
M5GFX 0.3.1 board_detect/m5/esp32s3.inl checks both PM1 pins under
pulldown before reading ID 0x2050. Sheet 2 gives 2.2 kΩ pull-ups. Against
45 kΩ nominal pulldowns the unloaded divider gives 0.953 VDD, above VIH.
Expect G47/48 high against weak bias and low against a driven low, even
after reset. G5 is the control. Check the electrical result independently
of board detection. More than one missing behavior can prevent a frame.

The first mixed run saw 120 hardware counts and 113 callbacks. The
driver acquires APB_MAX on I²S enable (IDF i2s_std.c and i2s_common.c),
so releasing CPU_MAX allows 80 MHz during playback. The initial 10 MHz
expectation overlooked this lock. Sample PCNT on ISR entry to locate gaps,
shift the train and omit the flash operation as a control. If programming
with non-IRAM interrupts disabled explains the gaps, they should move
with its busy interval and shrink without programming.

Electrical bias alone passed the pin check but neither program drew
a frame. The first harness also drove G4/G5 low in unrelated programs.
Removing that fixture changed the hardware I²C transaction counts from
20 to zero. Keep it only for programs requesting those stimuli.
M5GFX.cpp selects software port −1 for identification. EX216 models
controller transactions. [UM10204 §§3.1.3–3.1.10](https://www.nxp.com/docs/en/user-guide/UM10204.pdf)
predicts a ninth-clock ACK to 0x6e on G47/G48, no ACK to an absent
address, and two bytes 0x50,0x20 after selecting register zero and
issuing repeated START. A master NACK should leave SDA released.
Exercise this without Arduino, including a write and a missing supply.

The GPIO master check passed, but both programs still tried address
0x32. A separate selection happens first. IDF v5.5.1
[soc/efuse_defs.h](https://github.com/espressif/esp-idf/blob/v5.5.1/components/soc/esp32s3/include/soc/efuse_defs.h)
defines PICO as LGA56, code 1. M5GFX chooses the QFN56 list on the generic
chip's code 0. Expect K150 to advertise code 1 even after a reset while
the bare S3 keeps 0. Only then should the software probe try PM1.

### Reset timing prediction

Both unmodified programs produced SPI frames and the diagnostic
“SLPOUT before reset recovery”. Check the model against
[ST7789P3 v1.0 table 8 and SWRESET](https://www.lcdwiki.com/res/E32R24P/ST7789P3_SPEC_V1.0.pdf).
Table 8 associates notes 6 and 7 with reset during Sleep Out.
Expect a 5 ms recovery for hardware reset during Sleep In. Retain
the 120 ms SLPOUT exclusion after reset from Sleep Out. Software reset
in Sleep In separately requires the longer wait. Straddle each limit
before interpreting the warning. Preserve any violations.
