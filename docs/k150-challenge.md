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

## Reproduce

Use the [fork's normal ROM setup](k150.md#reproduce-the-checks).
No other project, device, capture or account is needed. The four
local checks require only Rust. The remaining checks use local builds
and fail with a missing-input message if explicitly selected without them.

```sh
cargo test --locked -p esp32s3 --test challenge
cargo test --locked -p esp32s3 --lib board::k150
```

Build the three ESP-IDF images with an activated v5.5.1 environment.
Use a fresh output directory. Set the target through the environment
so the example does not need a generated configuration in its sources.
The [probe](../esp32s3/probes/mixed/main/main.c) uses the board's
[Bosch image under its existing license](../esp32s3/src/board/k150/BOSCH-LICENSE).
It writes a scratch partition in the simulator. Every run starts
with a new flash array.

```sh
export K150_CHALLENGE="$PWD/target/k150-challenge"
export ESP32SIM_ROM_DIR="$PWD/web/wasm/fw"
export IDF_TARGET=esp32s3
mkdir -p "$K150_CHALLENGE"
b="$K150_CHALLENGE/gpio"
idf.py -C "$IDF_PATH/examples/peripherals/gpio/generic_gpio" -B "$b" -D SDKCONFIG="$b/sdkconfig" build
b="$K150_CHALLENGE/mixed"
idf.py -C esp32s3/probes/mixed -B "$b" -D SDKCONFIG="$b/sdkconfig" build
b="$K150_CHALLENGE/wrong"
idf.py -C esp32s3/probes/mixed -B "$b" -D SDKCONFIG="$b/sdkconfig" -D WRONG_PIN=ON build
```

For the two Arduino programs use PlatformIO Core 6.2.0 in a separate
environment. Verify the checked-out revision before building.
PlatformIO's platform 6.12.0 used Arduino-ESP32 2.0.17
(3.20017.241212+sha.dcc1105b), M5Unified and M5GFX 0.3.1 (MIT)
and ArduinoJson 7.4.3 (MIT). The source permits dependency upgrades.
Check the versions in the build output before comparing measurements.

```sh
export PLATFORMIO_CORE_DIR="$K150_CHALLENGE/pio"
s="$K150_CHALLENGE/sticky"
git clone https://github.com/martinciu/sticky.git "$s"
git -C "$s" checkout --detach 5fa42378ea73b6448d697cd651f27c885a8c034b
pio run -d "$s" -e r1_hello -e mic_speaker_demo
cp "$PLATFORMIO_CORE_DIR/packages/framework-arduinoespressif32/tools/partitions/boot_app0.bin" "$K150_CHALLENGE/"
git -C "$s" diff --exit-code HEAD
```

Run from the fork root. The host loads bootloader, partition table
and application at 0, 0x8000 and 0x10000. The PlatformIO images also
need boot_app0 at 0xe000. The host uses the public mask ROM and starts
the regular K150 constructor with USB supply and a serial host.

```sh
tools/fetch-demo-assets.sh --no-linux
cargo test --locked --release -p esp32s3 --test challenge -- --include-ignored --nocapture --test-threads=1
```

## What changed in the board

The [K150](../esp32s3/src/board/k150/mod.rs) now sets only PKG_VERSION
in RD_MAC_SPI_SYS_3, preserving the neighboring wafer revision. The
bare S3 retains its generic package. The G47 and G48 resistors win over
weak internal pulldowns. A device can still pull either pin low.
[Wire](../esp32s3/src/board/k150/wire.rs) receives software I²C on
those pins. It uses the same device implementations, supply state and
register pointers as both hardware controllers. The slow GPIO master
checks an absent address, repeated START, readback, NACK, release and
removal of BMI270 power without any M5 library.

The wire uses ideal low and released states, a single active master
and 7-bit addressing. It does not model RC rise time, stretching,
arbitration, conflicting push-pull drives or minimum setup times.
The board pull-up approximation assumes a powered processor. A GPIO
trace is separate from the controller byte scheduler. The tests do not
establish that simultaneous masters work.

The cold-display warning came from applying the 120 ms delay to every
hardware reset. The K150 now remembers the pre-reset mode. Independent
tests send SLPOUT one reference tick early and exactly at 5 ms or
120 ms. A separate case checks software reset from Sleep In. The warning
is retained for the early cases. Clearing the original warning makes
no claim about electrical margins, panel brightness or visible artifacts.

## A failed prediction and a misleading diagnostic at 5f10229d

Forcing QFN56 suppressed the hello frame, but removing both pull-ups
did **not**. The screen cannot prove correct bus bias. Check G47 and
G48 under a weak pulldown with and without the resistors, before and
after reset, and against an active low. Keep G5 as an unloaded control.
Keep the display observation separate from this electrical test.

Both sticky programs reported an unknown image and thousands of
out-of-range writes. The 8192 bytes in M5Unified 0.3.1
`BMI270_config.inl` hash to the same value as Bosch SensorAPI 41129fc.
`BMI270_Class.inl` resets the device and sends INIT_ADDR and INIT_DATA
without first writing INIT_CTRL=0. [Bosch DS000-08 §§4.4 and 5.2.64](https://www.bosch-sensortec.com/media/boschsensortec/downloads/datasheets/bst-bmi270-ds000.pdf)
gives a reset value of zero **and** specifies a write of zero. Whether
an omitted write actually works is unspecified. Capture the bytes for
diagnostics separately from recognizing the sequence. Predict one
missing-preparation diagnostic, a recognized image and no supported
ready prediction. A one-byte mutation must still mark the image unknown.
Verify the shared Bosch file against its independently derived digest.


### Narrower pull-up prediction

Direct pulldown tests distinguished the mutation. M5GFX 0.3.1
`lgfx/v1/platforms/esp32/common.inl` pinMode sets the open-drain bit,
writes high and enables output even for a pulldown measurement. At
5f10229d pad_levels treats enabled high as driven high. IDF v5.5.1
[S3 gpio_reg.h](https://github.com/espressif/esp-idf/blob/v5.5.1/components/soc/esp32s3/register/soc/gpio_reg.h#L308-L313)
gives PAD_DRIVER at bit 2. Releasing an open drain should allow a
pulldown to win without the board resistors. Predict low in that case,
high with board resistors or push-pull drive, and low with either
low driver. Change only the drive mode and check for a falling edge.
Then repeat both hello mutations unchanged.
