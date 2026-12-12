# EX280 · Which K150 predictions survive a change of assumptions?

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
