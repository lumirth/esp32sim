# EX277 host CPU checks

These runs check the shared emulator code outside the clocked K150.
[Board observations](../../k150-power.md) use simulated time.

Build 120c5dda and 48515795 separately using `cargo build --locked --release --bins`
with default release settings. Place esp32sim, esp32sim-c3 and esp32sim-c6
under target/verify/base and target/verify/gbins respectively. The
second comparison reuses the [EX276 build](../s3-service/README.md) of
035c01b3 in target/verify/frepeat. All reference binary digests match
the earlier receipts. Host was macOS arm64 with rustc 1.100.1.

```sh
tools/fetch-demo-assets.sh --no-linux
export ESP32SIM_ROM_DIR="$PWD/web/wasm/fw"
python3 docs/evidence/p4-cpu/cpu_pairs.py --base target/verify/base --new target/verify/gbins --pairs 3 --out target/verify/g-cpu.json
python3 docs/evidence/p4-cpu/cpu_pairs.py --base target/verify/frepeat --new target/verify/gbins --workloads s3-hello --pairs 7 --out target/verify/g-s3.json
```

Each workload had one warmup pair, then alternating measured pairs.
All guest instruction counts, exit codes and console digests matched.
Median child user CPU seconds follow.

| Workload | Reference | Reference s | 48515795 s | Change | Slower pairs |
| --- | --- | ---: | ---: | ---: | ---: |
| S3 Hello | 120c5dda | 0.42 | 0.45 | +7.14% | 3/3 |
| C3 Hello | 120c5dda | 4.64 | 4.91 | +5.82% | 3/3 |
| C6 Hello | 120c5dda | 2.54 | 2.66 | +4.72% | 3/3 |
| Pocket Tank | 120c5dda | 13.20 | 13.05 | −1.14% | 2/3 |
| S3 Hello | 035c01b3 | 0.48 | 0.48 | 0.00% | 4/7 |

The [upstream comparison](cpu.json) includes earlier fork changes.
The [previous fork comparison](s3.json) found equal S3 Hello medians
at 0.01 s resolution. Small samples and host variability limit attribution.
There is no estimate here for the cost of an active K150 board.

The files retain run order, commands, all measurements, aggregate load and
input hashes. Each records the SHA-256 of its original report. Wall
timestamps and absolute checkout prefixes were removed without changing
measurements. SHA-256 after normalization and addition of hashes follows.

```text
b83b92fbc85e24d41f44baec69eeb89ad097091bd73c8cb84c4a5c270a3c9348  cpu.json
c3af400e2eef0f2a4cb2eb392ec6891d21fddcc61569eca07c5c424663b5047b  s3.json
```
