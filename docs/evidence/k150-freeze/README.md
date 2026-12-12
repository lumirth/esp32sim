# EX280 · Reproduce the K150 decision checks

[Conclusions and exclusions](../../k150-freeze.md). The frozen model
and tests are **e7dad98be13aad8c53db1b19e9c1c317e45575c5**. Use the
later documentation checkout for this receipt and its comparison
script. It contains the same runtime and test sources. No application
repository, account, device or capture is required.

## What to run

For a quick change check, use the short tests. They cover six input
phases in each of five pad configurations at two batch sizes, then
three alarm races on each of three slow clocks with two sleep modes.
The challenge binary adds the local EX279 checks. No ROM is needed
for this subset.

```sh
cargo test --locked -p esp32s3 --test refinement --test challenge
```

For firmware, follow [EX279](../../k150-challenge.md#reproduce).
Its [source](../k150-challenge/sources.sha256) and
[firmware](../k150-challenge/firmware.sha256) lists identify these
inputs. A local rebuild can differ even with the same program sources.
A run with new bytes is a new experiment. Keep version and checksum
differences visible. Compare retained data, ordering and outcomes
before interpreting any change in an exact phase boundary.

The run used macOS arm64 and rustc 1.100.1. To isolate the challenge,
copy its test executable and **only** the listed boot inputs to a
fresh directory outside the repository. The following uses the EX279
environment variables and a POSIX shell. Set `receipt` to the absolute
path of this evidence directory in the documentation checkout.

```sh
export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export CARGO_PROFILE_RELEASE_DEBUG=0
out=$(mktemp -d)
cargo test --release --locked -p esp32s3 --test challenge --no-run --message-format=json >"$out/build.json"
exe=$(python3 -c 'import json,sys
for obj in map(json.loads,sys.stdin):
    if obj.get("target",{}).get("name")=="challenge" and obj.get("executable"):
        print(obj["executable"])' <"$out/build.json")
cp "$exe" "$out/challenge"
cp "$ESP32SIM_ROM_DIR/esp32s3_rev0_rom.elf" "$out/"
awk '$2 != "esp32s3_rev0_rom.elf" { print $2 }' "$receipt/../k150-challenge/firmware.sha256" >"$out/files"
(cd "$K150_CHALLENGE" && tar -cf - -T "$out/files") | tar -xf - -C "$out"
(cd "$out" && ESP32SIM_ROM_DIR="$out" K150_CHALLENGE="$out" ./challenge --include-ignored --nocapture --test-threads=1 >run.log)
python3 "$receipt/compare.py" "$out" "$out/run.log"
```

The executable uses relative paths under the two input roots and
emits result rows on stdout. Deny access to all checkouts and to
the network for the isolated execution. Do the comparison afterwards.
To explore one case without a complete replay use e.g.
`./challenge external_cross --include-ignored --nocapture --test-threads=1`
with the same input environment. The receipt checker requires a full
challenge run.

## How to read the results

[Mixed observations](mixed.csv) retain each run in order. A row
beginning with `start` is one bisection trial. A `cross` row uses
a fixed offset from 68,880,001 ticks. The suffix is the offset in
ticks. The fine midpoint is repeated as a control. Other cases use
the first marker poll as the origin. `phase` starts at 1.125 ms,
`edge` at 2.9 ms and both late cases at 6 ms. All other named cases
start at 1 ms.

- Fast and Fine charge one cycle with caps 64 and 1. Double and
  DoubleFine charge two. Fine modes also step each sleeping RTC
  edge. Step uses a separate one-cycle CostModel. Batch(n) varies
  just the instruction cap. Service, Fill, Beat, Trap, Wire and
  Delayed are the EX276 assumptions in the study.
- Slow changes flash only. The rc case uses 125 kHz and 16 MHz
  instead of 136 kHz and 17.5 MHz. The imu case changes readiness
  from 20 to 10 ms. Combined uses all three changes together with
  3.1 V and 40%/65% thresholds. The thresholds do not alter a
  host-driven logic level. The passive input experiment uses its
  own current, thresholds, leakage and loading.
- The window tick is absolute. Other simulator times are relative
  ticks at 240 MHz. Elapsed ends at the first poll with the complete
  report. Busy, dma, dfs and commit are the first polls showing flash
  unavailable, SPI3 pending with its DMA descriptor, 80 MHz residency
  and a published write. Zero means unobserved. Last busy is the last
  unavailable poll. Overlap counts 100 µs samples with both operations.
- Writes count log entries. At80 and at160 are residency in reference
  ticks. Active sums all CPU-rate buckets. Frames count transmitted
  stereo frames. Fills and dma_wait are service-profile I-cache fills
  and DMA wait ticks. Zeros without that profile mean unmeasured.
- Gaps record successive PCNT observations A-B where B differs
  from A+1, starting from A=0. The wrong route gives repeated 0-0.
  An empty field means no observed discontinuity. Wall time in µs
  starts immediately before ROM boot and includes the host checks.
  It is excluded from replay equality.

No full console, process or path records are included. The measured
quantities are preserved. The checker matches the multiset of mixed
observations, including duplicates. The firmware assertions separately
check the GPIO order, diagnostic outcomes, audio and display. Exact
replay of this evidence does not calibrate the execution model.

## Verification conditions

The model checkout was a separate clone. Before launch, the 17 boot
inputs matched the [EX279 manifest](../k150-challenge/firmware.sha256).
The executable ran serially from a temporary directory with all three
project checkouts inaccessible and networking disabled. The two short
tests passed there in 0.15 s. SHA-256 of the two host executables follows.
These identify local builds. The test itself does not require identical
host code generation.

```text
bf60cc3c52db7f3a3e98f6bb26ffbf30079be0f89fba14d6a2438fb024380d48  challenge
63f49cb6a7f33a1f055bfbb00d1626615a077ca00e8d9ded3c186b04587e69c6  refinement
```

[Lock probe setup](../../k150.md#reproduce-the-checks). The separate
two-core FreeRTOS test passed with these inputs.

```text
41ccff97bbca3b4ad929bd269852e30dce191007c2162fa6cd10d052d022abe4  bootloader/bootloader.bin
7f00b6c042a89b15b0cac534f82ed988caf29278ff5700b0c511eb1b5bb7c820  partition_table/partition-table.bin
efaa133a33db3ed6f492e047faec05fd631c1b9858a6a1064276048a4a144c75  locks.bin
```

The two controls below are from the paired tests. The standalone fast
checks also ran, earlier in the same process. Wall measurements are
microseconds, with other workspace tasks running. They should guide
test selection only.

| Control | Fast | Fine | Observed outcome |
| --- | ---: | ---: | --- |
| ESP-IDF GPIO | 243423 | 428413 | First poll at 8640000 ticks, stopped at 18240000. G4 high, G5 high, G4 low repeated three times. |
| Injected sensor timeout | 353075 | 1140709 | Sensor failure reported at 66720000 ticks in both. |
| sticky r1_hello | 1615560 | 11045304 | Same RGB565 frame at 1 s. |
| sticky mic_speaker_demo | 7525429 | 58043984 | VU / tone / VU samples and SPI transfer counts differ as recorded below. |

The two hello frames had SHA-256
`65d70baad1e2fe80eda5f067426a0ca64b380dab8d1faa6aaf43c6499392b51a`
in little-endian pixel order. The other program had 23,397 / 22,383
SPI3 transfers at 1.1 s and 75,212 / 72,552 at 2.1 s (fast / fine).
First observations of the three states were at reference ticks
266400000, 271200000, 326400000 and 266400000, 276000000, 331200000
respectively. Both had 4,867 TX frames and zero I²S0 RX bytes.

The isolated challenge passed all 21 tests in 539.95 s during an
overlapping workspace build and regression run. It produced 83 mixed
observations, including 34 cold boots for bisection. For the 11
one-cycle pairs outside the boundary study, fast wall times ranged
from 0.597 to 4.827 s (median 1.770), fine from 3.761 to 16.797 s
(median 4.694). Those 22 runs took 98.53 s combined. The spread
includes host load. No simulator deadline uses host time.

```text
afd18893c0f6d7db78abfd6744ebbadc3ae97d4a758f44fc5916767ebce49d20  mixed.csv
```

The [checker tests](test_compare.py) exercise an incomplete log, a
missing repetition, equal callback totals with different counter reads,
and a time change in each clock domain. Run
`python3 -B -m unittest discover -s docs/evidence/k150-freeze`.
Only wall-time changes may pass unchanged.

The full workspace suite passed 2,642 tests. It includes the short
checks and excludes the external firmware tests. The initial sandbox
denied local sockets in 31 tests. The rerun allowed those sockets
while denying access to the original checkouts. All 618 esp-soc
tests passed in the rerun. The isolated K150 run kept networking
disabled. Both Clippy commands passed. No golden outputs changed.
The production emulator is unchanged from EX279, so the [shared
code comparison](../k150-challenge/README.md#shared-gpio-cost)
still applies.

```sh
cargo clippy --offline --locked --workspace --all-targets -- -D warnings
cargo clippy --offline --locked --release --target wasm32-unknown-unknown -p esp32sim-wasm --features jit-tests -- -D warnings
cargo test --offline --locked --release --workspace -- --include-ignored --skip external_
cargo test --offline --locked --release -p esp32s3 --test k150 external_freertos -- --ignored
```

Use a populated Cargo cache, the public demo assets, the ROM and
lock-probe paths and the same release test profile as above.

A second serial execution of the same challenge binary and 17 inputs
passed all 21 tests in 455.11 s. The checker matched all 83 mixed rows.
The nine GPIO, timeout and sticky records, including standalone fast
runs, also matched after excluding only host wall-time fields. This
checks repeatability of the modeled results with identical binaries.
It says nothing about variation between manufactured boards.
