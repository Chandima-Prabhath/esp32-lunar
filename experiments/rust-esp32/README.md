# ESP32 Lunar — Rust experiment

This isolated experiment evaluates a `no_std` Rust firmware path on the
existing classic ESP32 prototype. It does not replace the TinyGo firmware,
change the production bootloader, publish OTA images, or alter `dev`/`main`.

## Why this experiment exists

The TinyGo version 398 web-control application exhausted its managed heap
after startup and then crashed during a later OTA check. The captured
measurements showed:

- after OTA: 106,880 bytes allocated, 38,640 bytes idle;
- after web-server startup: 145,248 bytes allocated, 272 bytes idle;
- later: 128,704 bytes allocated, 16,816 bytes idle, followed by
  `fatal error: out of memory`.

That is a product-level reliability failure. Rust is being evaluated because
a `no_std` design can remove the garbage-collected Go runtime and make
allocation, buffers, and task stacks explicit. It does not remove the memory
cost of Wi-Fi, TCP/IP, radio firmware, or scheduling.

## Initial technology choices

- `esp-hal = 1.3.0` for the bare-metal hardware layer.
- Espressif's Xtensa Rust toolchain for the classic ESP32 target
  `xtensa-esp32-none-elf`.
- `esp-println = 0.19.0` for initial UART diagnostics. This crate is
  deprecated upstream in favor of `esp-log`; it is deliberately temporary
  for the bring-up milestone and will be replaced when the logging path is
  integrated.
- The Xtensa target's `core` library is built from the installed Rust source
  using Cargo's nightly `build-std` support.
- No allocator, Wi-Fi, HTTP server, OTA, or LED GPIO assumptions in stage 0.

The existing ESP32 is revision 3.1, which meets esp-hal's documented minimum
revision 3.0 for the classic ESP32.

## Milestones

1. **HAL bring-up:** cross-compile a minimal image, initialize the chip, and
   print a UART banner. No hardware flashing is performed by CI.
2. **Radio bring-up:** pin compatible `esp-radio` and `esp-rtos` versions,
   connect to a station, and measure radio/allocator baseline.
3. **Control application:** bounded HTTP server, fixed-size request/response
   buffers, Moon Lamp state model, and simulated output. Do not assume an LED
   GPIO or driver until the product hardware is finalized.
4. **Soak and memory tests:** repeated requests, idle soak, reconnects, and
   controlled failure tests with allocator high-water and stack measurements.
5. **Architecture comparison:** compare equivalent TinyGo and Rust features,
   RAM use, flash size, thermal behavior, connection stability, and developer
   maintenance cost.
6. **OTA evaluation:** only after the Rust app is stable, design compatibility
   with the existing A/B bootloader. No OTA integration or release publishing
   is part of this initial experiment.

## Resource rules

- Prefer static or caller-owned fixed-size buffers for protocol data.
- Every queue, connection pool, task stack, and request size must be bounded.
- Avoid unbounded task spawning and per-request heap allocation.
- Do not use a global allocator until radio integration requires one; when
  required, size and instrument it explicitly.
- Keep CPU frequency at a measured, product-appropriate setting. Do not
  assume maximum frequency is necessary.
- Do not trade correctness or protocol safety for smaller binaries.
- Keep the experiment isolated from production source and release workflows.

## Build

The dedicated GitHub Actions workflow installs the Xtensa toolchain and builds
this crate for `xtensa-esp32-none-elf`. The project configuration uses nightly
Cargo `build-std` to compile `core` for Xtensa. For local development,
install the Espressif Xtensa toolchain with `espup`, then run:

```sh
cd experiments/rust-esp32
cargo build --release
```

This is a compile-only experiment. Do not flash it using the existing
TinyGo/OTA scripts; those scripts package a different image format and
bootloader contract.
