# EX278 • From the pad to a stored event

## Predictions at 846ebbbd

EX217 resolves digital drives. EX275 tests ideal transitions and EX277
adds passive G5 trajectories and powered devices. None tests whether
the configured hardware would retain the resulting signal.

- [S3 TRM v1.8](https://www.espressif.com/sites/default/files/documentation/esp32-s3_technical_reference_manual_en.pdf)
  §§6.4.2–4 and figures 6.4-1/2 give two independently bypassable
  sampling stages and a filter with a two-clock rejection boundary.
  At 40 MHz, schedule a change at tick 1. One rising stage should
  report it at 6, rising then falling at 9, two rising stages at 12.
  With just the filter, a high from 1 to 13 must be rejected. A
  stable high should be observable at 18. Changing APB during the wait
  must change the elapsed time without discarding earlier samples.
- Chapter 38 gives each PCNT unit its own threshold covering both
  pulse and control inputs. Route one pin to two units. The same pulse
  should count in one and be suppressed in the other. Polarity inversion
  should exchange rising and falling even without filtering.
- [Bosch BMI270 rev 1.6](https://www.bosch-sensortec.com/media/boschsensortec/downloads/datasheets/bst-bmi270-ds000.pdf)
  §§4.7.5–6 and 4.9 distinguish a live FIFO condition from its latched
  status. Two six-byte frames reach a 12-byte watermark. Reading status
  first cannot release a latched interrupt. Draining alone cannot either.
- [M5Stack's timed shutdown](https://github.com/m5stack/M5PM1/blob/315d2899c863ae34b59197392b9f4c59490751ef/examples/usb_interrupt_sleep/usb_interrupt_sleep.ino#L74-L96)
  starts a ten-second timer, spends five seconds plus another 100 ms
  awake and issues shutdown. Expect about 4.9 seconds off before power
  returns. Waking first by button must cancel the deferred power-on.
  VIN and 5VOUT readback should distinguish a USB supply from Grove
  power before the driver enables boost.

## Results

Implementation 7ba1dd2e and the combined G5 probe a19ab151 passed
[the independent checks](evidence/k150-inputs/README.md). EX217
establishes raw feedback and EX275 establishes pin scheduling. EX278
adds sampling and retention after that feedback, including powered
board inputs from EX277.

## What reaches the S3

The same stimulus now has four separate observations. A trace records a
drive or release. The input register reports a digital level. GPIO status
can remember an edge after that level disappears. PCNT can reject an
edge that reached GPIO status. Neither status nor a count dates the edge.

The [clocked S3](../esp32s3/src/sampling.rs) uses the
[ESP-IDF v5.5.1 S3 register definitions](https://github.com/espressif/esp-idf/tree/v5.5.1/components/soc/esp32s3/register/soc)
for IO_MUX, GPIO, SYSTEM and PCNT. GPIO matrix signal indices follow
[gpio_sig_map.h](https://github.com/espressif/esp-idf/blob/v5.5.1/components/soc/esp32s3/include/soc/gpio_sig_map.h).
The original fixed-clock machine keeps its direct path.

| Configuration | Observation with an input starting at tick 1 |
| --- | --- |
| FUN_IE clear | Digital read low. A host can still observe the wire. |
| 40 MHz APB, filter off | Bypass is immediate. One rising stage is visible by tick 6. Two rising stages require tick 12. |
| 80 MHz APB, 240 MHz CPU | Falling at tick 2, rising at 3, rising then falling at 5, rising then rising at 6. Half cycles round up only at the observation boundary. |
| 40 MHz APB, pad filter | The 12-tick pulse fails. Three successive rising samples at 6, 12, 18 pass a stable level. A switch to 10 MHz after tick 12 moves that last sample to 36. |
| Same filter and two rising stages | Low at 24 and high at 30. A falling drive at 25 does not retract the pending high. |
| 40 MHz APB, PCNT alone | Width 18 counts with a two-period threshold and fails with four. At threshold three, widths 17, 18 and 19 give 0, 1 and 1 counts at all six start phases. |
| PCNT threshold three, APB switches at 12 | The first 11 ticks contribute 11/6 periods. At 10 MHz the remaining 7/6 take 28 ticks. An end at 39 fails and 40 passes. |

[Sampling tests](../esp32s3/tests/sampling.rs) check inversion, control
glitches, independent units, release to a pull, disabled clocks, reset,
unrelated register writes and host stops. The [sleep test](../esp32s3/tests/timeline.rs)
holds the pad high across wake. A fresh transition counts after wake.
The scheduled pulse and service probes explicitly enable digital input.
The K150 passive G5 probe also opens the PCNT clock and releases reset.

The following choices matter near a boundary.

- The pad filter implements figure 6.4-2 with three matching rising samples.
  A transition exactly on a sample follows the sample. Cascaded flip-flops
  on one edge see the previous upstream state. Unknown setup time,
  metastability and die variation limit physical timing claims.
- PCNT rejects widths shorter than the programmed number of periods.
  Counting sample points instead can accept 17 ticks as three periods
  because the pulse overlaps ticks 6, 12 and 18. The model integrates
  APB time on pulse and control separately, accepts equality and uses
  the newly qualified control on a tie. Exact equality, register visibility
  and behavior near simultaneous changes remain assumptions. Bypass
  gives ideal edges. It establishes no minimum physical pulse width.
- The scheduler jumps past quiescent clocks. Pausing a unit, gating its
  clock or changing its filter starts it again from the current level.
  On waking, digital stages start from the pad level. Wake uses the
  resolved pad separately. Synchronizer retention and reconfiguration
  during a pulse require caution.

### Locating a missed pulse

Use a synthetic current source at G5. Apply +33 µA for 150 ns and
then −33 µA for 35 reference ticks. The default unit has 2 pF at
the pin, 3.3 V supply, half-supply thresholds and zero leakage. With
pulls off, I/C is 16.5 mV/ns. The rising and falling crossings are
100 and 200 ns from the start. A further 2 pF halves the peak to
1.2375 V. These inputs exercise the board equations without assuming
a particular sensor or light level.

| External load | APB | Pad filter | PCNT periods | Wire high | Rising IRQ | Count |
| --- | --- | --- | ---: | --- | --- | ---: |
| 0 pF | 40 MHz | on | 3 | 24–48 | yes | 1 |
| 2 pF | 40 MHz | on | 3 | none | no | 0 |
| 0 pF | 10 MHz | on | 3 | 24–48 | no | 0 |
| 0 pF | 40 MHz | on | 5 | 24–48 | yes | 0 |
| 0 pF | 10 MHz | off | 0 | 24–48 | yes | 1 |

The middle three cases have the same final count. The earliest missing
observation identifies which stage lost the pulse. The last case is
the ideal bypass control.

## What reaches PM1

[Bosch §§4.7.5–6, 4.9, 5.2.47–48](https://www.bosch-sensortec.com/media/boschsensortec/downloads/datasheets/bst-bmi270-ds000.pdf)
give a reset watermark of 512 bytes, inclusive watermark comparison,
separate status and pin behavior, and automatic FIFO flush conditions.
The [board probes](../esp32s3/src/board/k150/probes.rs) program a
12-byte watermark and map just that cause to an active-low INT1.

- At 32 ms there is one frame. At 42 ms there are two. Status reads
  0x82 because data ready also latched. Reading it leaves the watermark
  active. Draining one frame releases a non-latched output. A latched
  output waits for the next status read, which returns 0x02. The next
  read returns zero. The driven low wins over a PM1 pull-up.
- Six-byte frames fit 341 times in 2048 bytes. The model interprets
  Bosch's two-frame full warning as assertion at 339 frames. The test
  straddles that boundary after a drain. This is an inference. A zero
  watermark requires at least one byte here. Switching to header mode
  empties the FIFO. Header-mode storage, other sensors and features are
  outside this model.
- Initially the IRQ probes read zero even for live events. PM1 clears the
  status registers when no GPIO has the IRQ function (§VI). The probes
  now configure PYG1 before testing the PYG4 and supply flags.

The actual PM1 sampling cadence is unresolved. The default observes every
transition. For a sensitivity check, set `Unit.pm_scan_ticks` to 48000 and
vary `pm_scan_phase` in reference ticks. This is a hypothetical 200 µs
sampler for PYG4 with L2 on. Shutdown wake remains a separate path.

At 100 Hz a conversion is exactly 50 such intervals apart. The phase
can repeat indefinitely. Phases 0 and 37499 see the 37500-tick data-ready
pulse. Phases 37500 and 47999 miss it. All four see the latch. That
difference follows even without knowing the board's scan cadence. It
does not give a population miss rate.

## What survives shutdown

The [Chinese manual §IV.5 and revision table](https://github.com/m5stack/M5PM1/blob/315d2899c863ae34b59197392b9f4c59490751ef/docs/M5PM1_Datasheet_CN.pdf)
describes clearing TIM_CFG when power returns. M5Stack's example above
depends on an armed timer surviving shutdown. Its
[driver](https://github.com/m5stack/M5PM1/blob/315d2899c863ae34b59197392b9f4c59490751ef/src/M5PM1.cpp#L3461-L3510)
writes four little-endian bytes, arms action 3 and reloads with 0xa5.

The probe reproduces the register sequence and nominal waits. It issues
SYS_CMD 0xa1 at 5.1 s. L2 returns at 10 s from reload and CHIP_PU releases
1,663,554 ticks later under the default RC assumptions. The test omits
logging and transaction overhead. Disarm, earlier key wake and total
supply loss all prevent a later timer wake. The previous switch for
clearing POWERON on shutdown has been removed.

The profile still reports HW5/SW6. A later changelog row labeled SW:S
mentions one-shot clearing and a 4 V invalid threshold. The example
supports the countdown across shutdown. Exact one-shot behavior on
older revisions, the numeric encoding of SW:S and threshold behavior
near dropout remain unresolved.

VIN and 5VOUT now report ideal millivolts at 0x24–27 (§IV.3). USB alone
gives 5000 and 0. With boost they read 5000 and 5000. External Grove power
also gives 5000 at 5VOUT and is a separate source with boost disabled.
Switching boost off cannot manufacture an insertion event. Attempting
to enable boost against a live supply reports the §V.1 violation. There
is no inferred electrical protection, ADC noise or load regulation.
