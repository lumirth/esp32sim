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
extmem_reg.h, gdma_reg.h and spi_reg.h. FIFO depths are 24, 128 and 16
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
