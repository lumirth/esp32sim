# EX278 checks

The [input study](../../k150-inputs.md) gives predictions, measurements,
assumptions and links to the primary sources. [Source hashes](sources.sha256)
cover the S3 TRM v1.8, IDF v5.5.1 headers, Bosch DS000-08, M5Stack's
[hosted English manual](https://m5stack-doc.oss-cn-shenzhen.aliyuncs.com/1207/M5PM1_Datasheet_EN.pdf)
and the Chinese manual, driver and example at M5PM1 315d2899.
The board probes reproduce register operations. They do not execute the
Arduino sketch or depend on application firmware.

## Reproduction

Use macOS arm64 and rustc 1.100.1 for comparable host measurements.
For simulated outcomes, follow the [K150 setup](../../k150.md#reproduce-the-checks)
to fetch the ROMs and build the independent ESP-IDF v5.5.1 lock probe.
These checks use the release test profile with LTO off.

```sh
export ESP32SIM_ROM_DIR="$PWD/web/wasm/fw"
export K150_PROBE="$PWD/target/k150-locks"
export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_DEBUG=0
cargo test --locked --release -p esp32s3 --lib board::k150 -- --include-ignored
cargo test --locked --release -p esp32s3 --test sampling --test k150 --test timeline --test service -- --include-ignored
cargo test --locked --release --workspace -- --include-ignored --skip external_
```

At a19ab151 the focused runs passed 31 board checks and 36 integration
checks. The latter cover sampling (11), K150 including ROM and the external
lock probe (5), service (9) and timeline (11). These counts overlap the
workspace run. At 7ba1dd2e the workspace run passed 2628 checks. The
additional current pulse test at a19ab151 changes tests only and ran in
the focused suite. Native workspace and release WebAssembly Clippy
passed with warnings denied.

## Shared code cost

Build 120c5dda and 7ba1dd2e separately with
`cargo build --locked --release --bins` using default release settings.
Place esp32sim, esp32sim-c3 and esp32sim-c6 under target/verify/base
and target/verify/abins respectively. The [comparison](cpu.json) uses
one warmup pair and three alternating measured pairs per workload.

```sh
tools/fetch-demo-assets.sh --no-linux
export ESP32SIM_ROM_DIR="$PWD/web/wasm/fw"
python3 docs/evidence/p4-cpu/cpu_pairs.py --base target/verify/base --new target/verify/abins --pairs 3 --out target/verify/a-cpu.json
```

All 32 executions exited successfully. Per workload, instruction counts
and console hashes matched across all runs. The reference binaries and
demo files match the EX277 digests. Median child user CPU seconds follow.

| Workload | 120c5dda | 7ba1dd2e | Change | Slower pairs |
| --- | ---: | ---: | ---: | ---: |
| S3 Hello | 0.47 | 0.48 | +2.13% | 2/3 |
| C3 Hello | 6.79 | 6.79 | 0.00% | 2/3 |
| C6 Hello | 2.89 | 2.81 | −2.77% | 2/3 |
| Pocket Tank | 14.42 | 14.40 | −0.14% | 0/3 |

These fixed-clock workloads check for unintended changes in shared code.
They include earlier fork changes. The workspace checks overlapped the
early measurements and the sample is small. No speed improvement or
cost estimate for active K150 sampling follows from these medians.

The comparison retains commands, aggregate load, build and input hashes,
order and every measurement. It records the raw SHA-256. Wall timestamps
and absolute checkout prefixes were removed. SHA-256 after normalization
and addition of hashes follows.

```text
89b9b408f602cb4d903fc296329702833cbd9f48fa58325d67d5225e01a272b1  cpu.json
```
