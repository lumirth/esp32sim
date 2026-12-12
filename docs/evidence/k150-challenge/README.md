# EX279 checks

The [study](../../k150-challenge.md) gives predictions, failed predictions,
source links, reproduction commands and the limits of the observations.
The code under test is b3496c4a. All runs used the same S3 ROM.

## Inputs

[Source hashes](sources.sha256) are relative to the challenge input
directory. Here `idf/` is Espressif v5.5.1 at
`fcae32885b0296b32044cb99ecbdc50d98dddb83`. The sources and
Xtensa esp-14.2.0_20241119 toolchain were staged from cached SDK files.
The IDF example is Apache-2.0. The GPIO application source was unchanged.
`st.pdf` denotes the ST7789P3 v1.0 datasheet. The [previous input
study](../k150-inputs/sources.sha256) identifies Bosch DS000-08.

The two MIT-licensed sticky programs come from
`5fa42378ea73b6448d697cd651f27c885a8c034b`. Source blobs were
checked against the Git tree before building. The source list includes
the resolved M5GFX and M5Unified files used to explain identification
and the unexpected IMU sequence. Both environments used identical
pin driver and sensor upload sources. The mixed diagnostic and
wrong-pin build are from [the fork](../../../esp32s3/probes/mixed).

[Boot input hashes](firmware.sha256) identify the actual programs
under test. The paths are relative to the isolated run directory.
They are a record of this build. Version strings, dates, build paths
and unlocked transitive dependencies can change a local binary.
Recheck source versions before interpreting a difference. No linked
firmware or SDK binaries are distributed here.

## Verification

On macOS arm64 with rustc 1.100.1, run the native and WebAssembly lint
steps with warnings denied, then use the release test profile below.
Build the inputs in the [study](../../k150-challenge.md#reproduce)
and the [lock probe](../../k150.md#reproduce-the-checks) first.

```sh
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy --release --locked --target wasm32-unknown-unknown -p esp32sim-wasm --features jit-tests -- -D warnings
export ESP32SIM_ROM_DIR="$PWD/web/wasm/fw"
export K150_PROBE="$PWD/target/k150-locks"
export K150_CHALLENGE="$PWD/target/k150-challenge"
export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_DEBUG=0
cargo test --locked --release -p esp32s3 --test challenge
cargo test --locked --release -p esp32s3 --lib board::k150 -- --include-ignored
cargo test --locked --release -p esp32s3 --test sampling --test k150 --test timeline --test service -- --include-ignored
cargo test --locked --release -p esp32s3 --test challenge -- --include-ignored --nocapture --test-threads=1
cargo test --locked --release --workspace -- --include-ignored --skip external_
```

Both Clippy commands passed. The workspace passed 2,640 tests with
no golden updates. The fast challenge run took 0.02 s
for seven tests (five probes and two test-helper checks). The 34
K150 library checks took 0.07 s. Another 36 integration checks passed,
including the two-core lock probe. These counts overlap the workspace
tests.

For a separate run, copy the compiled challenge executable, the ROM
and the sixteen binary inputs listed alongside it to an empty temporary
directory. Preserve relative paths. Point both environment variables
`ESP32SIM_ROM_DIR` and `K150_CHALLENGE` there. Deny network and file
access to the source and application checkouts. Verify those denials
before starting the executable with
`--include-ignored --nocapture --test-threads=1`. The isolated run
passed 13 tests including six firmware tests. The first serial run
took 30.80 s during concurrent workspace checks. It included 12 fresh
ROM boots. The table separates boot through the first host observation
from total run time. These are wall times on one busy development host.

| Observation | Simulated time from reset | Wall time |
| --- | ---: | ---: |
| generic_gpio first cnt 0 | 36 ms | 0.46 s |
| Mixed window begin, five boots | 287 ms | 0.67–1.08 s |
| Wrong route window begin | 287 ms | 0.45 s |
| Sensor timeout reported | 278 ms | 1.03 s |
| Hello screen inspected | 1 s | 9.54 s |
| End of Side and audio sequence | 2.1 s | 10.57 s |

The remaining two boots test package and resistor mutations, each through
1 s of simulated time. Arduino observation times include execution after
startup. They are not measurements of time to first frame.

## Rebuilding from the committed diagnostic

The second build started with a Git archive of b3496c4a containing
only `esp32s3/probes/mixed`, the Bosch image and its license. It used
empty output directories, the same SDK and no network or access to
the application checkout. Both targets were configured with the study's
IDF options and built with Ninja. See [second input hashes](rebuild.sha256).
The isolated mixed, wrong-route and sensor-timeout tests passed again.
The five correctly routed result lines agreed exactly, including CPU
residency, busy samples, elapsed ticks, all counts and FIFO length.

The wrong-route control ended after 10,272,018 ticks in the first build
and 10,272,015 in the second. PCNT stayed at zero and the GPIO callback
count stayed at 120. Each pair of binaries repeated three times at its
own time. Crossing the two bootloaders with the two apps made the
difference follow the app. The allocated ELF sections of type
PROGBITS differed only in `.flash.appdesc`.

To isolate the effect, use the wrong-route inputs from the two builds.
The [IDF descriptor](https://github.com/espressif/esp-idf/blob/v5.5.1/components/esp_app_format/include/esp_app_desc.h)
starts 32 bytes into this ESP32-S3 image. Take the first app as a byte
array and independently substitute each of these slices from the second
app, with upper bounds excluded.

| Field | App byte offsets |
| --- | --- |
| Version | 48 to 80 |
| Compile time | 112 to 128 |
| ELF digest | 176 to 208 |

For each changed byte XOR its old and new values into the checksum byte
33 bytes from the end. Recompute the last 32 bytes as SHA-256 of all
preceding bytes. Substituting all three fields reproduced the second
binary byte for byte. Run `external_wrong_pin` with the original
bootloader for all eight combinations in disposable input directories.
All four using the first ELF digest took 10,272,018 ticks. All four
using the second digest took 10,272,015. Every run gave zero counts
and 120 callbacks. This isolates sensitivity to the digest and its
dependent checksums. It does not determine which instruction caused
the difference. A three-tick difference in a polled report boundary
is no measure of physical interrupt jitter.

## Shared GPIO cost

Use separate release builds with default settings and
`cargo build --locked --release --bins`. Put esp32sim, esp32sim-c3
and esp32sim-c6 from upstream 120c5dda in target/verify/base, the
previous [EX278 build](../k150-inputs/README.md) in target/verify/abins
and b3496c4a in target/verify/hfinal. The commands use the demo assets
and ROM environment above. Unset the three release profile overrides
before building these executables.

```sh
python3 docs/evidence/p4-cpu/cpu_pairs.py --base target/verify/base --new target/verify/hfinal --pairs 3 --out target/verify/hfinal-cpu.json
python3 docs/evidence/p4-cpu/cpu_pairs.py --base target/verify/base --new target/verify/hfinal --pairs 9 --workloads s3-hello --out target/verify/hrecheck-cpu.json
python3 docs/evidence/p4-cpu/cpu_pairs.py --base target/verify/abins --new target/verify/hfinal --pairs 9 --workloads s3-hello --out target/verify/hprior-cpu.json
```

One warmup pair precedes alternating measured pairs. The table uses
median child user CPU seconds. The [first run](cpu.json) overlapped
workspace checks and a guest build. The two S3 repeats ran after them.

| Workload | Reference | Base | b3496c4a | Change | Slower pairs |
| --- | --- | ---: | ---: | ---: | ---: |
| S3 Hello | 120c5dda | 0.48 | 0.57 | +18.75% | 3/3 |
| C3 Hello | 120c5dda | 5.29 | 5.30 | +0.19% | 2/3 |
| C6 Hello | 120c5dda | 3.97 | 3.87 | −2.52% | 2/3 |
| Pocket Tank | 120c5dda | 18.58 | 20.88 | +12.38% | 1/3 |
| [S3 Hello repeat](s3-repeat.json) | 120c5dda | 0.50 | 0.55 | +10.00% | 7/9 |
| [S3 Hello vs EX278](s3-prior.json) | 7ba1dd2e | 0.57 | 0.59 | +3.51% | 5/9 |

All 72 runs exited successfully. Instruction counts and console hashes
matched for each workload. Input and reference executable hashes match
EX278. S3 Hello warrants attention because the higher median persisted
on repetition against upstream. Against the earlier fork the difference
was smaller and changed sign across pairs. Pocket Tank's higher median
coincided with only one slower pair. Host load varied substantially.
These data cannot isolate the cost of open-drain resolution or predict
active K150 simulation speed.

The JSON files retain every measurement, executable and input hashes,
commands and raw result hashes. Wall timestamps and absolute checkout
prefixes were removed. Normalized SHA-256 values follow.

```text
1d1da68e35abc69a64d0a9b40ff433ce92b42fd3cc641ef0202b03fc84613f9a  cpu.json
efcf7a297164ac8db0866ef615b6809fa8dd9c709ee021f549cbb6489b98304b  s3-repeat.json
fdf30dc477fc312014c72f7553cb521c55912c7eeed79eab06461ea83c7a6959  s3-prior.json
```
