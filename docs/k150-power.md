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
  The LCD must lose state. U1 can keep the codec alive and U4 can keep
  the sensor running. U19 should still respond to PYG3 when PYG2 falls.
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

## Using a board

Use [machine_with_unit](../esp32s3/src/board/k150/mod.rs) to run a named
set of conditions. `machine(inputs)` uses the reference unit. The boots
in [the board guide](k150.md) start with the processor released.
For a cut while running, handle `Stop::SwReset` by looking at
`m.bus.board.processor_power()`. A software reset returns `Running`.
For a board power cut, advance the independent supervisor, then reboot.

```rust
use esp_soc::board::ProcessorPower;
match m.bus.board.processor_power() {
    ProcessorPower::Running => { m.reboot(); }
    _ => {
        if m.bus.advance_power_off(until).unwrap() {
            m.reboot();
        }
    }
}
```

A false result means the board reached the host deadline while still off
or starting. Supply the next stimulus at that time. Release all board borrows
before calling the bus. A premature reboot leaves reset asserted. The stopped
interval costs elapsed reference time but no processor or RTC cycles. Resume
the same timeline. For supply or key changes between runs, flush pending ticks,
apply the inputs, advance the board to the current time and refresh the tick
budget. The USB host is a separate stimulus. Disconnect it explicitly on
cable removal. The model does not implement charging or a battery discharge curve.

### Which state survives

| Path | Physical connection | Simulated consequence |
| --- | --- | --- |
| L0 | VBUS_L0 via U3 to PM1 | PM1 retains 32 bytes at 0xa0 through S3 power loss. Removing the last supply clears them. |
| L1 | U4 to BMI270 and R6 | A loss erases device configuration. On the next rise the 450 µs communication guard starts again. |
| L2 | U2 to PICO-1 and LCD regulator input | The CPU stops. Flash loses power and reports any interrupted span. On cold boot SRAM, PSRAM, RTC memories and RTC registers lose state. The host fills volatile memory with zeros as one possible result. |
| Display | L2 via U5, enabled by PYG2 | Supply loss erases GRAM. G21 controls reset. G38 is separate backlight PWM. |
| Codec | VBUS_L0 via U1, also enabled by PYG2 | A held PYG2 can preserve codec registers without the display. S3 access still requires L2 and the I²C link. |
| Speaker | VBUS_L0 to U19, PYG3 pulse control | A codec shutdown leaves amplifier mode alone. Driving PYG3 low for 500 µs shuts it down. |
| Emitter | GROVE_5V via J2 pins 6/8 and CN1 pins 5/7, gate G46 | Require boost or an outside source. D10 isolates USB. Only gate and supply are modeled. |

VUSB_IN through U7/U6 is one way to power the board. The external HAT
supply path through U11 has no separate stimulus yet. Presence inputs are
ideal. PM1 compares battery voltage with 2000 + 7.81 × BATT_LVP in mV,
with a 100 mV recovery margin. At the default setting the two boundaries
are 2499.84 and 2599.84 mV. A VIN input can bypass the lockout. Supply
selection, propagation and detection use board event boundaries. Analog
backfeed, brownout while writing, rail slew shape and inrush remain unknown.

### Reset, interrupt and wake assumptions

The [PM1 model](../esp32s3/src/board/k150/power.rs) interprets 0xa1 as
shutdown with HOLD_CFG, 0xa2 as restart and 0xa3 as download. Reset clears
HOLD. The raw DCDC bit controls L2 directly. It does not invoke a complete
shutdown sequence. The watchdog, timer and key continue on supervisor time.
The watchdog uses the reset path. Reset cause 1, zero disarmed watchdog
count after reset, and a full discharge of CHIP_PU on every cut are model
choices. Short dips could retain charge or memory.

- Figure 4 specifies a 500 ms restart interval. For download the model
  also uses 500 ms off, then holds G0 low for 500 ms from power return.
  Figure 3 leaves the exact relative timing uncertain. G0 is sampled at
  CHIP_PU release and changing it afterwards leaves the strap unchanged.
- R40 (10 kΩ) and C50 (1 µF) give 10 ms nominal. After the selected
  ramp delay the model uses a supply step. Release at a fraction f costs
  −RC ln(1−f). Fractions 0.25, 0.5 and 0.75 give 2.877, 6.931 and
  13.863 ms. Component tolerances and the actual trip point remain open.
- Table 3 gives zero for TIM_CFG after power-off. The timer application
  example explicitly permits power-on from off. The default preserves
  an armed POWERON action across a commanded shutdown. Set
  `retain_poweron_timer = false` to test the table interpretation. Both
  clear the timer after it fires. Counter readback rounds up. Click
  classification uses press duration and waits the configured double-click
  window after release. Debounce, scanning cadence, mixed button gestures
  and exact races between events remain unresolved.
- Plain input changes reach IRQ status when an IRQ pin is selected.
  The model gates output with the masks while preserving pending bits.
  Wake flags keep the wake interrupt set. Clear the source first, then
  the interrupt. Removing the final IRQ function clears all three banks.
  PYG1 drives G13, normally as an active-low open drain. Use a pull-up.
  A released, unbiased digital input reads high in the generic GPIO model.
- BMI270 INT1 reaches PYG4. An enabled, active-low accelerometer interrupt
  pulls it down. The model distinguishes the 1/6400 s pulse from a latch
  cleared by reading INT_STATUS_1. Reading acceleration clears the separate
  data flag. The PM1 samples every modeled transition. Its actual scan
  interval and minimum detectable pulse width are unknown. The 100 ms
  wake process described for I²C idle sleep is not a measured GPIO scan rate.
  FIFO and feature interrupts, charge status changes on PYG0, PM1 special
  functions, bus contention and driver strength are unmodeled.
- With L1 off, R6 no longer guarantees a high. Absent a PM1 pull,
  `unpowered_int1 = None` retains the last sample. Forcing low during
  collapse can trigger wake without any motion. Treat a conclusion that
  depends on this choice as unresolved. Conflicting PM1 wake requests are
  reported and the conflicting pair is disabled. Hardware priority is unknown.

## Exposed pins and observation choices

Sheet 4 numbers CN2 from the daughterboard. CN2 positions 1–8 carry
GND, 5V_VBUS, boot G0, G1, G8, battery, SYS_3V3 and 5V_IN. Positions
9–16 carry G3, G2, G44, G43, G7, G6, G4 and G5. The Grove pair is
G9/G10, USB D−/D+ is G19/G20. G0 has R46 to L2 and open-drain boot
control. Front G11 and Side G12 have 10 kΩ and 1 nF networks. The
model accepts resolved button levels. G47 SDA and G48 SCL share L2
pull-ups of 2.2 kΩ with PM1 at 0x6e, BMI270 at 0x68 and the switched
codec at 0x18. Each controller must route both pins.
They share a register pointer per device. The simulator
times bytes but lacks multi-master arbitration and bus capacitance.

G5 goes from CN2.16 via CN1.13 and J2.14 to U20 pad 10. No pull or
sensor is drawn on this line. [Pad](../esp32s3/src/board/k150/unit.rs)
uses the programmed digital input and weak pulls, explicit initial voltage
and logic state, load capacitance and signed constant current. Read
`board.borrow().unit()` into a local before calling `pad.segment`.
Use reference ticks for the endpoints and nA for current. Split intervals
at every drive or pad configuration change. Do not schedule a second
driver or run through a reset on an old trajectory. The resulting events
enter the ordinary GPIO queue. The solver covers a passive input with
linear leakage, no clamp conduction and no active output.

The package specifies 2 pF and 45 kΩ typical at 3.3 V, 25 °C and
50 nA input current limits. Connector, trace and external loads are
additional. The digital guarantees leave the region between 0.25 and
0.75 VDD unspecified. For one fixed unit choose ordered falling/rising
thresholds in that interval. A pull-up at 3.3 V gives 90 ns nominal RC
at 2 pF. The half-supply crossing is 62.38 ns, or 15 ticks rounded up.
With another 2 pF it takes 30 ticks. A 40 µA sink sets the equilibrium
to 1.5 V so half supply is never reached. Without a pull, use I/C for
the slope. These calculations describe the pad voltage only.

Choose the unit once before boot. RC_FAST feeds the CPU mux and the I²C
source. RTC calibration and sleep use the same RC_SLOW. Supply sets both
the pull voltage and the thresholds. A single CHIP_PU trajectory gates both
cores, and startup choices persist for flash and the IMU. The 40 MHz
crystal is fixed. No joint production distribution is known. A sweep
should vary one assumption at a time before combining them. Never draw
new parameters per pulse or retry. Keep environmental loads independent.

## What can observe the same input?

Use the [S3 TRM v1.8](https://www.espressif.com/sites/default/files/documentation/esp32-s3_technical_reference_manual_en.pdf)
and [IDF v5.5.1 S3 register headers](https://github.com/espressif/esp-idf/tree/v5.5.1/components/soc/esp32s3/register/soc)
to separate hardware constraints from emulator coverage. G5 can feed several
digital matrix inputs at once. Its RTC, touch and ADC modes change the pad
configuration. A voltage trajectory calculated for one configuration cannot
be reused blindly under another.

| Path | Acquisition and storage | What the fork can test today | Next discriminating check |
| --- | --- | --- | --- |
| GPIO matrix and IRQ, §6.4 | IO_MUX input enable and pulls, optional filter and two synchronization stages. An edge sets a bit. Multiple edges can coalesce. | Scheduled levels, status, IRQ routing and sleep wake. An ideal latch can see a pulse missed by loads. | Sweep phase, filter, APB changes and IRQ clear races. Measure missed edges separately from late service. |
| Timer groups, system timer and MCPWM, chs. 11–12 and §36.3.4 | A counter read in an ISR dates the read. MCPWM has three capture channels per submodule, each with a 32-bit timestamp and prescaler. | Timer clocks, alarms and interrupts. The PWM generator model lacks capture input timing. | Send two edges before servicing. Check timebase, selected polarity, overwrite and stalled CPU behavior. |
| PCNT, ch. 38 | Four units, each with two channels sharing a counter. Input filter counts APB cycles. Events and limits retain counts, no individual timestamps. | Matrix edges and count/limit events, including a stopped digital clock. Glitch qualification is missing. | Compare phase, polarity, count windows and overflow under the same service delays as capture. |
| RMT, §§37.3.2–5 | Two 15-bit durations plus levels per word. RX channels 4–7, 48 words per block, optional additional blocks, wrap, threshold service, idle termination and RX DMA on channel 7. | The fork's transmitter work does not establish RX capture. | Check quantization, filter and minimum width before delivery to RAM. Then test wrap, long gaps, full buffers and contested DMA. |
| ADC1 channel 4, §39.3 | Analog acquisition with attenuation and a sampling window. Digital controller DMA records are 32 bits with 12 data bits. | Host analog input and a one-shot result at START. Acquisition settling and continuous conversion service are open. | Sweep source impedance and acquisition phase, then count incomplete conversions and losses at the DMA boundary. |
| TOUCH5, §39.2 | The controller charges and discharges the node. Slope, thresholds and measurement cycles determine the accumulated result. | No validated G5 charge/discharge measurement path. | Recompute loading during each phase. Check whether separate inputs produce distinguishable counts within the available window. |
| LX7 polling, §§1.8.16, 6.4 | GPIO_IN loads or the dedicated eight-bit EE.GET_GPIO_IN instruction. Software owns buffering. | Ordinary loads and interrupts at several assumed costs. The PIE table lists the dedicated instruction as unimplemented. | Sweep access phase, instruction cost, cache and arbitration. Check the dedicated route independently before comparing CPU budgets. |

Two useful bounds follow before implementing a receiver. A GPIO filter
requires more than two APB clocks, so 25 ns at 80 MHz lies on the
excluded boundary. RMT equation 37.1 requires a width **greater than**
5 × T_APB + 6 × T_RMT_SCLK. With RMT sourced from undivided APB
the bound is 137.5 ns at 80 MHz and 275 ns at 40 MHz. With APB at
80 MHz and RMT on the 40 MHz crystal it is 212.5 ns. All three
configurations satisfy equation 37.2. A 12.5 ns counter
tick alone cannot establish 12.5 ns capture. Conversely the absence of an
RX engine in this emulator supplies no bound at all.

For every candidate keep the same underlying stimulus, unit, clock
schedule, distractor traffic and observation interval. Recompute the
terminal voltage where the input itself changes the circuit. Compare
retained information, first loss, service deadline, storage, CPU work
and sensitivity to unresolved timing. A hardware bound can exclude
a particular configuration. A missing model, a single phase, or an
arbitrary instruction price cannot exclude a peripheral. This survey
selects no acquisition method.

## EX277 observations

[Probes](../esp32s3/src/board/k150/probes.rs) at 48515795 test the
predictions at ed18523a. EX216 provides I²C byte deadlines. EX274 and
EX275 provide the clocked board and input scheduler. The new checks
follow autonomous transitions even while both cores lack power.

- At 40 MHz XTAL with 100 source clocks per SCL cycle, START takes
  two clocks and the three bytes cost 27 SCL periods. A keyed shutdown
  reaches the supervisor at clock 2702, before STOP. An unfinished flash
  program reports offset 8 and length 4. The previous image survives as
  one possible outcome. Entering download via the same bus reaches the
  S3 ROM loader. USB configuration has to be established again.
- The restart interval ends after 120,000,000 reference ticks. At the
  default threshold, CHIP_PU needs another 1,663,554 ticks. An early
  reboot attempt cannot execute guest instructions. Separate checks
  cover active and sleeping watchdog expiry, held key, download lock,
  double-click, wake flags and one-second timed power-on. The latter
  succeeds only under the example interpretation.
- The accelerometer starts at 100 Hz after a 20 ms initialization
  assumption. At 32 ms, an unmasked interrupt wakes light sleep.
  Masking it keeps the CPU asleep with the event still observable.
  The 37,500-tick pulse ends independently of status readback.
  With L1 held the same signal can start a powered-off processor.
  An early version conflated removal of the pull-up with sensor activity.
  The low-on-loss test now distinguishes this earlier wake by time.
- A mixed 1 ms window includes a conversion at 132 ms, one USB frame,
  50 audio frames and 200 bytes of DMA reads. A two-byte RGB565 pixel
  reaches GRAM on the 32nd 40 MHz CPU clock at 20 MHz SPI, while a
  codec mute write is in progress. Disconnecting G46 disables emitter
  drive with the panel still on. I²S DMA progresses at the configured
  rate. These checks do not measure exact arbitration between all clients.
- G5 crossings arrive at the predicted 15 and 30 ticks and reach PCNT.
  With 10 pF total and no pulls, 16.5 µA for 1 µs drives the voltage
  near 1.65 V. The 3.0 V, +50 nA specimen reads high and the 3.6 V,
  −50 nA specimen reads low, including after reboot. This is a
  sensitivity result. The current limits were characterized at 3.3 V.
- Two setup failures mattered. The byte tests now select XTAL/1
  explicitly and program I²S TX_BITS_MOD at bit 13. Enabling legacy
  instruction-sized waveform scheduling prevented priced ROM boot.
  The clocked MMIO path already delivers GPIO changes and supports the
  independent scheduler. Both ROM routes are checked with that path.

### Reproduction

Use the [board guide](k150.md) to fetch the public ROM and demo assets.
The board-only suite includes the ROM loader probe with ignored tests
enabled. The separate local FreeRTOS lock probe uses the guide's build.

```sh
export ESP32SIM_ROM_DIR="$PWD/web/wasm/fw"
export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_DEBUG=0
cargo test --locked --release -p esp32s3 --lib board::k150 -- --include-ignored
cargo test --locked --release --workspace -- --include-ignored --skip external_
```

SHA-256 of the inputs above, including the [I²S header](https://github.com/espressif/esp-idf/blob/v5.5.1/components/soc/esp32s3/register/soc/i2s_reg.h),
follows. The [EX276 receipt](s3-service.md) also records the ROM, TRM
and Hello World input hashes.

```text
e5272c97bbe52d6937bde89c9c85bfddb7d1d076145e4d2b960ff596c20d0226  K150 schematic
c6daffd0ab89d8de50c0a19f35f94321bc6c9511ad017dd242a3e765d88a96b6  M5PM1 manual
44daca9121111a9c7df437e18c3c153258a20e68fe57fcd3bd9be593ad162979  PICO-1 datasheet
0dab40659d3a8598af76a0b2da1fd8a216aeb87254541632c89145f974694af7  BMI270 datasheet
7f74115fd1bc072325160ae66ec01f544e3bf5de1e1393d029f661e46c5ffe10  M5PM1_Class.inl
79f4a80f5f730d09ab59e5963cf6ac11f5aefceecc2ee3e0c7fd6b0b00c6f360  i2s_reg.h
```

On native macOS arm64 with rustc 1.100.1 the release workspace passed
2,615 tests with 40 filtered. The 27 board unit tests included the ROM
loader. A separate release run included the FreeRTOS lock probe and
all 35 tests across k150, timeline, clocks, serial_time and flash_log
passed. Native all-target and wasm32 jit-tests Clippy passed with
warnings denied. [Host CPU checks](evidence/k150-power/README.md) include
the earlier fork and upstream references.
