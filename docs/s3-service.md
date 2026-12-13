# Clocked S3 resource experiments

## Predictions before execution

EX276 builds on EX050, EX051, EX073, EX074 and EX131. Those separate CPU
contention and cache prices from DMA. Here the EX275 scheduler must preserve
ordering when LX7 programs and a running EX235 SPI3 channel request the same
resource. The FIFO implementation builds on mikroverk/esp32sim#490
(732166c4). That change retains bytes across SPI transactions. These probes
also observe individual grants and wire consumption inside one transaction.
No client application supplies an expected result.

- A 40 MHz CPU issues once per six reference ticks at one cycle per issue.
  A three-cycle taken jump triples that interval. A masked IRQ should
  leave guest code running. Once unmasked, changing the assumed entry
  price must move the first handler instruction. A synchronous exception
  must also consume its configured cost.
- A quad SDR payload at 80 MHz transfers one byte per six reference ticks.
  A 32-byte line therefore takes at least 192 ticks. For an assumed octal
  DDR device at 80 MHz the payload takes 48 ticks. These calculations omit
  command, address, turnaround, dummy, refresh and controller overhead.
  An IRAM loop needs neither fill. A warm loop can run while a cold one
  waits. A fetch ending at a line boundary must not fetch the next line
  solely because the decoder reads four bytes.
- Both cores share I and D caches. Two misses to the same line cannot
  yield a free hit on unfinished data. Different lines sharing a serial
  port wait for one another. Changing CPU rate cannot change the pending
  memory transfer's duration. Disabling a cache or shutting one core's
  port must invalidate conclusions that depend on that access.
- For a single-lane SPI3 data phase at APB/2 a byte takes 16 APB edges.
  A memory beat samples only its own bytes. Overwriting a fetched byte
  cannot change the transfer, changing a later byte before its read can.
  Writeback, EOF on push or pop, wire completion and interrupt delivery
  are distinct. Reset must not publish an unfinished beat.
- Input can outrun memory. A bounded queue must eventually overrun and
  report lost data. An incomplete buffer must never report successful EOF.
  With ordinary service, earlier receive bytes become visible before the
  last byte and descriptor publication. Both directions must agree across
  subdivisions of the same device clock interval.

## Evidence

[ESP32-S3 TRM v1.8](https://www.espressif.com/sites/default/files/documentation/esp32-s3_technical_reference_manual_en.pdf)
§§3.4–3.5, 4.3.3 and ch. 30. [ESP-IDF v5.5.1 S3 register headers](https://github.com/espressif/esp-idf/tree/v5.5.1/components/soc/esp32s3/register/soc)
extmem_reg.h, gdma_reg.h, system_reg.h and spi_reg.h. FIFO depths are 24, 128 and 16
bytes. Treating these as one 168-byte queue is an approximation. The manual
distinguishes EOF mode at entry and exit. Exact CPU costs, replacement
policy, overlapping requests, tie order, memory service, the wire startup
policy and the relative timing of descriptor writes are hypotheses.

## Additional arbitration prediction

The CPU and SPI contention check leaves GDMA vs GDMA untested. TRM §§3.4.3,
3.4.12 and 3.6.4 give a second independent producer. Connect a transmit
channel to the receive channel of the same number for a memory copy.
When both copies have more work and both halves of a pair have priority 9,
that pair should finish before a priority 0 competitor advances. With
equal priorities, both must advance before either can monopolize the port.
An already granted beat finishes first. A competing SPI3 request must obey
the same rule, even if the CPU frequency changes during the copy. These
are ordering predictions. A four-byte internal grant and the depth of the
copy staging buffer are hypotheses.

### Pricing cross-check

The [SRAM](../esp32s3/tests/fixtures/sram-cost-receipt.json) and
[opcode](../esp32s3/tests/fixtures/opcode-cost-receipt.json) receipts
cover a QFN56 S3 rev 0.2 at 240 MHz under IDF 6.1. They support one
cycle per straight-line issue, no extra cycle for an independent aligned
load, and three cycles for a direct jump in those programs. Applying that
to other clock settings and packages is an assumption. The [register-read
receipt](../esp32s3/tests/fixtures/mmio-read-receipt.json) also documents
the selected flash and PSRAM modes in its test setup. Its address-specific
MMIO timings do not generalize to arbitrary register loads.

The initial 00c4a329 profile charged the CPU and DMA three reference ticks
per internal access. That incorrectly limited even straight-line code in
IRAM to 80 million instructions/s at 240 MHz. The corrected profile
separates the two. CPU SRAM access adds no service beyond issue when the
port is free. A DMA grant occupies the port and can delay the CPU.
Set `memory.internal` to explore a slower shared bank and `dma_sram` to
vary the DMA beat cost independently. MMIO and ROM have zero extra
service by default. Load-use hazards, exact register prices and
instruction-specific pipeline stalls remain unresolved.

## Running the experiment

Predictions at 7e2bf8c7 and 80c66587. Implementation at 00c4a329,
corrected CPU pricing and final assertions at 8dfcfed4.
The core and transfer probes run without ROM, SDK, host
time or private inputs. The last command is a separate compatibility check.

```sh
cargo test --locked --release -p esp32s3 --test service --test stream
tools/fetch-demo-assets.sh --no-linux
ESP32SIM_ROM_DIR="$PWD/web/wasm/fw" cargo test --locked --release -p esp32s3 --test k150 normal_and_download -- --ignored
```

Use [service::attach](../esp32s3/src/service.rs) once before peripheral
setup, after creating a clocked S3 or the [K150](k150.md). It installs
the per-instruction model, sets reset defaults for cache ports, GDMA
clock, reset and EOF mode, and returns a handle for CPU counters. Use
`Timeline::default().run_to` with an absolute target in 240 MHz ticks.
`bus.observations()` reports service completion, contention, cache
events and SPI progress since reset. A run that stops for unavailable
cache access or reports `unsupported` cannot support a timing conclusion.

```rust
use esp32s3::{board::k150, service, timeline::Timeline};
let (mut machine, board) = k150::machine(Default::default());
let mut profile = service::Profile::payload_only();
profile.memory.flash.latency = 48; // experimental overhead in reference ticks
let cpu = service::attach(&mut machine, profile).unwrap();
// Load the ROM and flash before boot, as in esp32s3/tests/k150.rs.
```

## Results

[Execution probes](../esp32s3/tests/service.rs) use hand-encoded instructions.
Each duration below follows from the selected profile. CCOUNT continues
through stalls. CPU and port prices overlap, so the next issue waits for
both to finish.

| Probe | Observed |
| --- | --- |
| IRAM at 240 MHz over 12 ticks | 12 narrow NOPs, 12 independent aligned loads or four jumps, with either three or 24 ticks per DMA beat |
| IRAM at 40 MHz over 72 ticks | 12 narrow NOPs or four taken jumps |
| GPIO interrupt while masked | Three jumps in 54 ticks. Unmasking then delayed the first handler instruction by 12 or 54 ticks at two or nine cycles per trap. An illegal instruction gave the same two delays with a different cause. |
| IRQ during a cold flash fetch | An edge at tick 20 was pending by tick 24. Trap entry waited for the next issue at 192. CCOUNT reached 32 during the fill. |
| Three-byte jump starting at byte 29 or 30 of a 32-byte flash line | One or two cold fills, then one or two hits. Switching CPU from 40 to 10 MHz at tick 24 kept the service deadline at tick 192 or 384. |
| Two simultaneous loads from IRAM code | First service ended at tick 192. The second ended at 192 for the same flash line, 384 for another flash line, 240 for PSRAM. A separate warm ICache loop issued ten jumps during a DCache miss. |
| PSRAM stores to five conflicting lines | With four assumed ways, the fifth evicted a dirty line. A 16, 32 or 64 byte line cost 24, 48 or 96 ticks per fill or eviction. |
| Disabled cache, closed core port, invalid geometry | Diagnostic stop. Two virtual pages mapping one physical line shared a hit until invalidation. Chip reset dropped the outstanding stall. |

The [timeline probes](../esp32s3/tests/timeline.rs) also count through
entry itself. At 40 MHz a slot of three CPU cycles costs 18 ticks. A
narrow NOP followed by a window overflow before a load consumes 36
ticks, retires one instruction and adds six to CCOUNT, including across
wrap. A one-slot interpreter batch, a 64-slot batch and per-instruction
service give the same result. GPIO interrupt entry and wake from WAITI
also advance CCOUNT by the whole slot. A core can trap before fetching
or charging an instruction. The scheduler accounts for that slot once,
including on cores that already charge it internally.

```sh
cargo test --locked --release -p esp32s3 --test timeline --test service
cargo test --locked --release -p esp-soc --test cost_model
```

[Transfer probes](../esp32s3/tests/stream.rs) drive the register interface.
At 80 MHz APB and APB/2 SCLK one byte consumes 16 APB edges.

| Probe | Observed |
| --- | --- |
| Eight-byte SPI3 TX | After edge one the first four bytes were immutable. Overwriting both words then changed only the second. Ownership returned after edge two. EOF reached CPU line 9 on edge two or 129 according to mode. SPI DONE reached line 5 on edge 129. Clearing pending status did not replay it. |
| Seven-byte SPI3 RX | First four bytes reached RAM on edge 65. SPI DONE at 112 preceded final length, owner and successful EOF at 113. Stopping or resetting before a grant completed suppressed its write. |
| Two eight-byte memory copies | After four grants, priority 9 had transferred eight bytes and priority 0 had transferred none. At equal priority each transferred four bytes. A later priority 9 SPI request preserved an already granted copy read across a CPU divider change. |
| 32-byte PSRAM TX while executing a cold flash jump | A write to byte 16 at tick 48 changed the wire payload with contention enabled. Independent service had already read that byte. **The payload depends on the contention assumption.** |
| Synthetic RX stress, first write scheduled 7919, 7920 or 7921 ticks after the fourth byte | The 169th byte fit at 7919 and overflowed at 7921. At 7920 it fit only if memory won the tie. **The outcome depends on event order.** Both loss cases raised errors without successful EOF. |

The stress delay deliberately spans 165 byte times. It is an adversarial
test of a finite queue, with no claim that a board sustains that latency.
The [public ROM boot](../esp32s3/tests/k150.rs) reached Hello World and
recorded both instruction fills and hits. It cannot determine the prices.

## Where the model stops

- The CPU executes an instruction and its functional memory effects at
  issue. The model delays the **next** issue. It cannot resolve a race
  inside an instruction, speculative fetch, exact pipeline or interrupt
  latency, or stale CPU data after a DMA write. A diagnostic stop can
  follow an already visible effect.
- Shared I and D caches use physical tags, four assumed ways, round-robin
  replacement, write allocation and one outstanding fill per cache. Supported
  invalidations conservatively discard all tags in the affected cache.
  Maintenance writebacks, prefetch, locking, bank conflicts and MMU
  remapping during an outstanding grant are outside the experiment.
- Accesses reserve service in request order. Internal SRAM is one resource.
  Flash and PSRAM share another. Setting `memory.contention = false` removes
  port queuing while retaining cache dependencies. Base prices are payload
  floors for **selected** bus modes. They do not track MSPI register changes.
  Vary `issue`, `taken_branch`, `trap`, memory prices and `wire_first` on
  fresh machines before drawing any timing conclusion.
- The GDMA arbiter covers SPI3 and paired memory copies. It rotates among
  equal priorities on each grant. It stages one beat per copy and combines
  the SPI FIFOs, packing bytes toward the consumer for register reads.
  Descriptor reads and writeback have no separate service charge. A gated
  channel can abandon a reservation without recovering its port time.
  Other peripherals still use their existing transfer models.
- SPI3 DMA covers byte-aligned, one-direction SDR data phases. Arm the link
  before starting SPI. TX starts fetching on the SPI command and begins
  shifting after its first grant. The board receives TX once at the end
  and supplies RX once at the start. Bytes can survive a short TX phase.
  Stop, reset or relink cancels active work. Restarting an appended chain,
  pre-command prefetch, full duplex, exact FIFO partition movement and
  recovery after overflow are unresolved. The affected transfer stops on loss.
  The snapshot-only delay knob cannot be combined with this profile.

## Reproduction details

Tests ran on native macOS arm64 with rustc 1.100.1 and the locked
dependencies. For the test suite, release LTO was off, codegen units
16 and debug info off. No guest timings use host time. The optional
FreeRTOS locks test in [the board guide](k150.md) still uses the
batched scheduler. The ROM boot above exercises the new profile.

SHA-256 of the inputs used for the service probes and the board boot
follows. The source headers are from the ESP-IDF version linked above.

```text
4484bf8a69035ec42a731c58c64ada6fbd1f1618c5559409f134d9ea083f444f  trm.pdf
9e92edd5e9835fb4bbefa829839d3cfbde4c7d2eb0f1987af9c4a153fa6f6dfa  extmem_reg.h
38d0378340c6378732848616915fcfea0a2f5f6f6b10869c4a5b75deb38aa80c  gdma_reg.h
2df49ba69f6fd9f65759b0dbc2065023386efe34833c28724ee28f12413be1c2  spi_reg.h
83439de5edf634caa160c8ca925cc0867f04faa9b01ac3ef5d7970bba2ac6f3c  system_reg.h
c0ce0f338d1de1bdc6efbef1591779a2a42c1ab7d759d3c6ae8ae63a7dd34cfd  esp32s3_rev0_rom.elf
7efecb4df4463ece11ab286068a505ecd174f66fd4aacc53d887fcb9c18f0579  public/hello-bootloader.bin
7f00b6c042a89b15b0cac534f82ed988caf29278ff5700b0c511eb1b5bb7c820  public/hello-ptable.bin
d9142e72453e8b71f6903f4dd869a4ee09c34d94cfafcb4f4309f8d2bf9040c9  public/hello_world.bin
```

## Regression checks

The release workspace suite at 8dfcfed4 passed 2,600 tests using
`--include-ignored --skip external_` (40 filtered). The separately run
K150 tests included the local lock probe. Both Clippy targets passed.
The WebAssembly section check and 16 demos passed. The browser JIT
dependency moved under its existing target condition in 035c01b3.
Both Clippy targets and the native WebAssembly package tests were
checked again after that manifest change.

[Host CPU comparisons](evidence/s3-service/README.md) matched instruction
counts and console hashes for all four workloads with the profile off.
S3 Hello was slower on repeat. The final code took 0.46 s at the median
versus 0.44 s for the upstream reference.

## Integer load dependencies

EX067 and EX138 distinguish independent issue from a use of a
just-loaded scalar. The strict SRAM model applies this distinction to
a limited instruction set. The block translator folds it into the
price of generated code. The separate EX276 service path decodes the
recorded instruction after execution. Enable `Profile::sram_load_use`
to carry the loaded register from one recorded issue to the next on
the same core. Check the decoded read mask, even for instructions with
an immediate in one of the register fields. A trap, an idle issue or
a reset clears the dependency. A host pause preserves it.

Reproduce with `cargo test --release -p esp32s3 --test service`. At
40 MHz one core cycle takes six reference ticks. In `load_then_consume`
an adjacent integer add followed by RSR.CCOUNT gives the following
counter at the RSR. The observations agree across a host pause just
after the load.

| SRAM load and consumer | Cycles |
| --- | ---: |
| Dependent add, uniform issue control | 2 |
| Dependent add, one cycle per issue and interlock | 3 |
| NOP between load and dependent add | 3 |
| Independent add | 2 |
| Dependent add, two cycles per issue | 4 |

An extra cycle goes on the consumer's completion price. The service
model still makes architectural effects visible at issue and handles
bus waits separately. The hypothesis extends the scalar word-load
rule to integer loads classified by `xtensa_lx7::exec::load_result`
from the SRAM windows. It counts an adjacent dependence even if the
bus also stalls. It assigns no extra wait to a paired consumer after
a two-cycle issue slot. The second probe interleaves dependent narrow
loads on two cores and checks for one wait apiece. Flash, MMIO and
overwrite-only destinations should each give zero waits.
