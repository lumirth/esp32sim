# EX280 · Which K150 predictions survive a change of assumptions?

**Use [e7dad98be13aad8c53db1b19e9c1c317e45575c5](https://github.com/lumirth/esp32sim/commit/e7dad98be13aad8c53db1b19e9c1c317e45575c5)
for the K150 model and tests.** This freezes the model used for the
experiment. The emulator source matches b55ce38e. The new work is in
the independent checks. [Reproduce the runs](evidence/k150-freeze/README.md)
or [inspect the measurements](evidence/k150-freeze/mixed.csv).

**A callback count is a property of the service schedule.** At the
same physical input times two schedulers saw the same total at the
pulse counter and disagreed about the number of callbacks. The finer
mode is the reference for the *specified execution model*. A different
price for instructions, memory or device service can still change the
result. There is no measured bound on the error of either schedule.

## Decisions for users of the model

| Decision | Defensible observation and independent check | Limit and action if it matters |
| --- | --- | --- |
| Identify and power the board | The [EX279 identification controls](k150-challenge.md) distinguish the fitted package and the internal pull-ups. [EX277](k150-power.md) tests which registers, rails and devices survive a cut. | Use the K150 constructor. The bare S3 and direct device calls skip wiring. Sweep CHIP_PU thresholds for reset races. Actual flash die, rail ramps, brief dips and partially written bytes remain uncertain. |
| Decide whether an input reached the processor | [EX278](k150-inputs.md) separates pad drives, sampled levels, status and PCNT. [The new test](../esp32s3/tests/refinement.rs) varies the same current pulse across units and six phases. | Report the first stage that lost information. Never infer an optical threshold, operating distance or production yield from a digital trace. Supply external current and capacitance separately. |
| Count events under load | [Mixed firmware](../esp32s3/probes/mixed/main/main.c) observed all 120 long pulses at PCNT and zero on a wrong route. A handler sometimes serviced several rises under one pending bit. | PCNT totals give no per-edge times. Keep the clock active, verify routing, filters and capacity. The totals cannot choose a receiver. See [unqualified paths](k150-power.md#what-can-observe-the-same-input) for RX capture, ADC, touch and timer alternatives. |
| Use fast scheduling | The 64-instruction cap is useful for discovery and for the specific retained-data checks below. The one-instruction schedule agrees with a separate per-issue model at the disputed start. | Repeat timing-dependent decisions with a cap of one and vary execution and service costs. If order, loss, data or outcome differs, report both. Never convert a borderline fast result to a pass by adding a fixed guard interval. |
| Predict a wake | RTC jumps and one-edge steps agree for all 18 independent alarm races. [PM1 scans](k150-inputs.md#what-reaches-pm1) can miss a transient that a level latch preserves. | Check the source, latch, scan phase, power path and clock separately. The external supervisor and S3 wake mechanisms have different conditions. Simultaneous events follow a model convention. |
| Rely on clocks or flash | [EX274–275](k150.md) check lock changes and clock domains. This run observed four ordered flash commits. Changing program time changes which events get serviced. | Use command count and the actual busy window. Unknown overhead, cache state, arbitration and execution prices prevent a worst-case latency claim. [EX276](s3-service.md#results) can change a byte or an overrun at a service tie. |
| Trust a device result | Compare pixels, routed frames, stored samples and flash bytes separately. The two unmodified programs and the fault cases exercise detection, display and control transitions. | Preserve missing BMI270 preparation, unsupported microphone input and partial codec behavior as separate results. USB checks cover modeled transactions and SOF, leaving host enumeration and analog attach open. No acoustic, optical, brightness or battery-life claim. |

## Predictions at b55ce38e

[EX275](k150.md) tested short programs and clock boundaries.
[EX276](s3-service.md) varied resource costs. [EX278](k150-inputs.md)
separated input stages. [EX279](k150-challenge.md) measured callback
loss in one dual-core image with a 64-instruction batch limit.
Here the same bytes must face two different questions.

1. Does reducing the batch limit from 64 to one, and stepping every
   sleeping RTC tick, change observed outcomes at **fixed** prices?
   Expect identical input counts, failure classification and device data
   with wide margins. Check the first and last callback gaps, event order,
   residency and elapsed time separately. A changed result at a boundary
   restricts use of the faster mode. Neither mode is a silicon oracle.
2. Which conclusions survive a change of price or specimen? Repeat with
   two cycles per issue, then use EX276 cache, branch, trap, wire ordering
   and DMA service assumptions. Compare flash profiles alone and with
   a second unit. Keep one set of parameters throughout a boot. Do not
   assign probabilities to combinations or infer a tolerance distribution.

[The S3 flash table](https://www.espressif.com/sites/default/files/documentation/esp32-s3_datasheet_en.pdf)
lists 0.8 and 5 ms for typical and maximum page programming.
[IDF 5.5.1](https://docs.espressif.com/projects/esp-idf/en/v5.5.1/esp32s3/api-reference/system/intr_alloc.html#iram-safe-interrupt-handlers)
defers handlers registered without IRAM safety during flash operations.
Expect long G5 pulses to reach PCNT on the correct route. With flash
idle, expect 120 callbacks. Early arrivals during programming may leave
one pending flag. A 6 ms start recovered them in EX279. Test whether
that conclusion fails for slow programming. Require actual overlap and
inspect the stored data, even on runs with missing events. Expect G6
misrouting and sensor timeout to remain distinguishable under refinement.
Try a nearby train at the end of the typical busy interval. No assumption
of monotonic loss at a specific phase.

Use [PICO-1 table 3-4](https://www.espressif.com/sites/default/files/documentation/esp32-s3-pico-1_datasheet_en.pdf)
and the [passive pad model](k150-power.md) independently. A 33 µA
source into 2 pF for 150 ns raises voltage by 2.475 V. A threshold
near 0.75 VDD or extra load can remove a crossing. A lower threshold
widens the high pulse. Vary the relative phase of clocked observation
and distinguish crossings, sampled edges and retained counts.
Straddle the sleep timer with an independent pin event. Expect the first
eligible event to wake the CPU, with both flags at a tie. Compare actual
wake time and causes even when the final pin level is identical.

The workload identity and frame controls come from EX279. Record
unsupported paths and residual ambiguity. A partial program, missing
input or stopped model cannot count as evidence for a peripheral limit.

### Local phase prediction

The first pair changed residency at 80 MHz while preserving the
callback count. Starting at ticks 240000 and 270000 gave different
first-handler counts in each mode. Bisect that one bracket separately
per mode using the count as the classification. Keep opposite endpoints
without assuming global monotonicity. Expect a local flip between two
adjacent ticks. If these differ across modes, cross-run the endpoints.
A difference on identical inputs would rule out accelerated callback
predictions there even if the total counter still agrees.

For the service profile isolate the added flash latency, DMA beat,
trap price and wire order before combining them. The EX276 model
cannot assign production likelihoods. Look for different sampled
ordering of first flash publication and clock change on slow units.
Compare durations of the same underlying observations independently
of any differences in the count of samples.

### Tie-breaker at the observed disagreement

The first bisection put the two flips 234 ticks apart. At 240468
ticks one mode returned 113 callbacks and the other returned 112.
Cross both pairs of adjacent endpoints. Sweep intermediate batch
limits and use the separate per-instruction CostModel path charging
one cycle for every issue including traps. Expect closer agreement
with batch one than with 64. Check that the window marker also
occurred at the same time. A tie-breaker tests the simulator's own
ordering, without establishing which timing occurs on a board.

## Results

### A reproducible disagreement at fixed input times

The [test](../esp32s3/tests/challenge/qualification.rs) schedules 120 rises,
60,000 ticks apart, each followed by a fall after 15,000 ticks.
A tick is 1/240 µs. For this comparison add each offset below to
**68,880,001 ticks after reset**. This fixed anchor prevents a host poll
that happens to end one tick earlier in one run from moving the input.

| First rise offset | Batch 64 callbacks | Batch 1 callbacks | PCNT on the first callback, 64 / 1 |
| ---: | ---: | ---: | ---: |
| 240355 | 112 | 112 | 9 / 9 |
| 240356 | 113 | 112 | 9 / 9 |
| 240468 | 113 | 112 | 8 / 9 |
| 240589 | 113 | 112 | 8 / 9 |
| 240590 | 113 | 113 | 8 / 9 |

PCNT ended at 120 throughout. At 240590 both handlers ran 113 times,
yet the finer run read 9 twice in succession. The guest records PCNT
on entry to the handler. It is possible for another edge to arrive
after clearing a pending flag and before reading the counter. A repeated
value alone cannot date either event. **Even matching totals did not
establish matching observations.**

Independent bisections found the local flips 234 ticks (0.975 µs)
apart. At offset 240468 a constant one-cycle CostModel and batch one
both returned 112. The cap limits one ready core's work while the other
waits. Each block can move the visibility of a memory access relative
to another core. At this same absolute time
caps 2, 4 and 8 also returned 112. Caps 16 and 32 returned 113.
The cap-8 marker poll was one tick earlier. The input stayed fixed.
No evidence
makes 234 ticks an upper bound, or a particular quantum safe in general.
The branch does not adjust device timings to force agreement.

### Cost of refinement

In the 11 paired one-cycle cases outside the boundary search, the
two schedules agreed on callback counts, recorded gaps, FIFO bytes,
writes and audio frame counts. The largest difference in the report
interval was 27 ticks. Time attributed to 80 MHz differed by up to
1,599 ticks and time at 160 MHz by up to 1,626 ticks. These are
observed differences on this sample. The first sampled clock change
differed by at most one tick in this group, with 100 µs polling.

Median wall time per cold boot through the mixed report was 1.77 s
at cap 64 and 4.69 s at cap one on a busy host. Keep the full 34-boot
bisection for investigating a boundary. The five paired offsets
above reproduce the distinction directly. For routine changes the
[short electrical and sleep checks](../esp32s3/tests/refinement.rs)
cover 78 configurations in a fraction of a second without a ROM.

### Busy time, throughput and missed events

These runs repeat the [EX279 polling contract](k150-challenge.md#where-the-edges-went).
Delays start at the first 1 ms host poll seeing the marker, so runs
at different prices measure the same workload-relative experiment.
The first rise is at 1 ms unless specified. The 100 µs polls can
place two events in the same interval. They cannot order those events.

| Unit or execution assumption | Callbacks at 1 ms | Callbacks at 6 ms | Last sampled busy time at 1 ms start |
| --- | ---: | ---: | ---: |
| Reference, no program | 120 | — | none |
| Reference, 0.8 ms per command | 112 | 120 | 2.9 ms |
| Slow flash, 5 ms per command | 45 | 65 | 19.7 ms |
| RC clocks changed together | 114 | — | 2.6 ms |
| Sensor ready in 10 ms | 112 | — | 2.9 ms |
| Second specimen with slow flash | 47 | — | 19.4 ms |
| Reference at two cycles per issue | 111 | — | 3.3 ms |

The 256 bytes commit in four consecutive writes. Four commands can
occupy about 20 ms with the slow setting. The first observed commit
moved from 0.5 to 4.7 ms, and the first 80 MHz residency from 12.9 to
29.9 ms. In both cases sampled DMA activity overlapped the flash busy
period and the first publication preceded the frequency drop. The
guest drained four six-byte acceleration samples in the reference
case and five in the slow case. The longer workload changed the data
available to the reader. All the checked output bytes remained correct.

Changing the two RC inputs moved the first poll observing the marker
from 287 to 288 ms. Reducing sensor readiness to 10 ms alone changed
neither that poll nor the counts. The firmware waits 25 ms before
checking status. Earlier readiness would matter to a different polling
strategy. This run cannot attribute the RC difference to a particular
oscillator or to startup alone.

Use these prices as sensitivity inputs. The [flash model](k150.md#usb-and-flash)
charges a page program time to each submitted operation, including
partial pages. Neither exact command times for this package nor the
relation between write length and latency is known. The guest's
interrupt allocation and the flash driver's critical sections also
affect the service gap. The slow result falsifies a **general** 6 ms
rule within this model. It supplies no universal wait time.

### Execution and arbitration

[Service](s3-service.md) attaches a separate per-issue model and
tracks shared memory service. The following changes are relative
to its payload-only profile. Each is a hypothesis. They do not
change the firmware or the flash program time.

| Assumption | Callbacks | Instruction fills | 16 kHz transmit frames |
| --- | ---: | ---: | ---: |
| EX276 payload only | 113 | 3273 | 645 |
| 48 extra flash service ticks | 112 | 3282 | 666 |
| Six ticks per internal DMA beat | 113 | 3273 | 645 |
| Six cycles per trap | 113 | 3267 | 645 |
| Wire first on a simultaneous boundary | 113 | 3273 | 645 |
| All four changes | 112 | 3278 | 665 |

There were no reported lost service bytes or unsupported accesses here.
The modeled DMA wait counter stayed at zero. This workload therefore
cannot settle arbitration under contention. Retain the independent
[EX276 overrun counterexample](s3-service.md#results) when testing
a path with competing traffic. This table cannot be extrapolated to
an unmodeled capture engine.

### Input stages and wake

[The short tests](../esp32s3/tests/refinement.rs) use a running LX7
loop at 40 MHz and a G5 current pulse, without an optical model.
The [S3 TRM](https://www.espressif.com/sites/default/files/documentation/esp32-s3_technical_reference_manual_en.pdf)
figure 6.4-2 and chapter 38 describe distinct filters. The model samples
the pad before a coincident drive, requires three matching samples at
the pad filter and accepts equality at the three-period PCNT threshold.
Changing either assumption can matter.

| Passive input and settings | High crossings | GPIO flags | Counts |
| --- | ---: | ---: | ---: |
| 3.3 V, 2 pF, half-supply thresholds, pad filter | 6 | 6 | 6 |
| Same, thresholds 60% rising and 59% falling, bypass | 6 | 6 | 0 |
| Same narrow pulse with pad filter | 6 | 3 | 3 |
| 3.6 V, 72% rising, 60% falling, −50 nA leakage | 0 | 0 | 0 |
| Reference plus 2 pF | 0 | 0 | 0 |

Both schedules matched all six start phases in each row. The initial
calculation applied the three-period check directly to the 15-tick
narrow pulse. That was correct only in bypass. In three phases the
pad filter emits a high lasting 18 ticks. The PCNT filter sees that
new width. Applying filters independently to the raw waveform would
miss this result. Thresholds in the unspecified region are illustrative
and the trials have no statistical weights.

For sleep the alarm count equals one millisecond of the selected
125, 136 or 150 kHz clock. An independent level arrives one reference
tick early, on the alarm or one tick late. Both schedules wake at
239999, 240000 and 240000 ticks respectively, with GPIO, both flags
and timer only. No CPU cycles elapsed. This checks RTC advancement
and tie handling in the model. It cannot resolve asynchronous setup
time on a real pad.

### Unmodified programs and failures

The two runs of the generic GPIO example reported the same nine
events in order. Each group was G4 high, G5 high and G4 low. Both
saw the first counter print at 36 ms. Injecting 100 ms sensor
readiness produced the timeout marker at 278 ms in both schedules.
The wrong-route control retained all 120 callbacks with PCNT at
zero. These are checks on detecting a particular failure.

Both schedules produced a byte-identical hello frame. The Side press
still took the second program through VU, tone and VU again. It sent
4,867 frames at the observed 22,050 Hz clock in each run. Yet at 2.1 s
the fast run had issued 75,212 SPI3 transfers and the fine run 72,552.
The first tone and return samples were at 1.13 and 1.36 s in the fast
run, versus 1.15 and 1.38 s in the fine run. Polling resolution was
10 ms. The UI state sequence is a stronger result here than a predicted
frame rate or response deadline. The microphone receive counter stayed
at zero. Both sensor uploads retained the [EX279 preparation diagnostic](k150-challenge.md#independent-firmware).

### Practical use

- Screen broad cases with the short probes. Keep both a positive
  control and a case that must lose the observation at the intended
  stage. A published callback total cannot substitute for a check of
  the event sequence.
- Recheck candidate boundaries with identical absolute stimuli,
  cap one and single-tick sleep. Separate command completion, IRQ
  service and guest reads. If two signals are inseparable with the
  available observation, carry that ambiguity forward.
- Change the cost model and board assumptions separately. Use a
  fixed unit across retries. Keep both sides of a changed conclusion.
  An unsupported feature is an open question about the simulator.
  These tests do not rank all available hardware paths or measure
  real-world reliability.
