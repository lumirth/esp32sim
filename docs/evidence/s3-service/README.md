# EX276 host cost with the service profile off

[Guest experiments and limitations](../../s3-service.md). The measurements
here check the ordinary release binaries. The benchmark does not install
a cost model. These are host CPU seconds, independent of simulated time.

Build the reference (120c5dda) and first implementation (00c4a329)
separately with `cargo build --locked --release --bins` using rustc
1.100.1. Put the three named binaries for each build under
`target/verify/base` and `target/verify/fbins` respectively. For the
repeat build 035c01b3 with `cargo build --locked --release --bin esp32sim`
and put the S3 binary under `target/verify/frepeat`.

```sh
tools/fetch-demo-assets.sh --no-linux
export ESP32SIM_ROM_DIR="$PWD/web/wasm/fw"
python3 docs/evidence/p4-cpu/cpu_pairs.py --base target/verify/base --new target/verify/fbins --pairs 3 --out target/verify/f-cpu.json
python3 docs/evidence/p4-cpu/cpu_pairs.py --base target/verify/base --new target/verify/frepeat --workloads s3-hello --pairs 7 --out target/verify/f-repeat.json
python3 docs/evidence/p4-cpu/cpu_pairs.py --base target/verify/base --new target/verify/fbins --workloads s3-hello --pairs 7 --out target/verify/f-first.json
```

[First run](cpu.json) on macOS arm64, one warmup pair followed by three
alternating pairs. All exits, instruction counts and console SHA-256 hashes
matched. Median user CPU time increased across the set.

| Workload | Reference (s) | Fork (s) | Change |
| --- | ---: | ---: | ---: |
| S3 Hello | 0.65 | 0.71 | +9.23% |
| C3 Hello | 6.85 | 6.97 | +1.75% |
| C6 Hello | 4.03 | 4.14 | +2.73% |
| Pocket Tank | 16.17 | 16.93 | +4.70% |

Other tests and builds were active. Pocket Tank ranged from 15.67 to
22.24 seconds on the fork. The comparison includes earlier fork changes
and upstream SPI queue work. It cannot attribute a change to the service
model alone.

After the other runs ended, seven alternating pairs of S3 Hello on
[035c01b3](repeat.json) gave 0.44 s vs 0.46 s (+4.55%, five of seven
slower). Repeating with [00c4a329](first.json) gave 0.43 s vs 0.46 s
(+6.98%, seven of seven slower). Both matched the same instruction counts
and console digest. Treat the repeatable increase as a host performance
cost on this workload. The samples have 0.01 s granularity.

The JSON files retain all samples, alternating order, aggregate load,
commands and hashes. Absolute repository prefixes and wall timestamps
were removed. The original report hashes are in each file. SHA-256 of
the normalized files follows.

```text
fe82f23a2b1a4f17ccd671e9dc81239d19dd4753f2e0ae41efff82f7b120ba57  cpu.json
3d033b250c82a3e6e9237829893c8190309b8a8244cf0eb602da9e4dc50407a8  first.json
df3223dfe65317acc052b31d26453fb4f22fbf2536d5d54e08eeba2280213588  repeat.json
```
