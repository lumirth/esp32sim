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
