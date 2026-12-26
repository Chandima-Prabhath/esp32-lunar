# ESP32 Lunar — Rust experiment

This isolated experiment evaluates a `no_std` Rust firmware path on the
existing classic ESP32 prototype. It does not replace the TinyGo firmware,
change the production bootloader, publish OTA images, or alter `dev`/`main`.

## Why this experiment exists

The TinyGo version 398 web-control application exhausted its managed heap
after startup and then crashed during a later OTA check. Captured measurements
showed 106,880 bytes allocated / 38,640 bytes idle after OTA, then 145,248
bytes allocated / only 272 bytes idle after web-server startup, followed by a
later out-of-memory failure.

Rust is being evaluated because a `no_std` design can remove the garbage-
collected Go runtime and make allocation, buffers, and task stacks explicit.
It does not remove the memory cost of Wi-Fi, TCP/IP, radio firmware, or
scheduling.

## Technology choices

- `esp-hal = 1.3.0` for the bare-metal hardware layer.
- Espressif's Xtensa Rust toolchain for `xtensa-esp32-none-elf`.
- `esp-println = 0.19.0` for initial UART diagnostics; temporary for bring-up.
- `esp-bootloader-esp-idf = 0.7.0` for the ESP-IDF-compatible app descriptor
  and linker/bootloader integration.
- Nightly Cargo `build-std` compiles `core` for Xtensa in CI.

The existing ESP32 is revision 3.1, which meets esp-hal's documented minimum
revision 3.0 for the classic ESP32.

## Milestones

1. **HAL bring-up:** cross-compile, initialize the chip, and print a UART
   banner. No hardware flashing is performed by CI.
2. **Low-power baseline:** explicitly configure 80 MHz and use interrupt-driven
   idle instead of a permanent busy-spin. This is a baseline, not yet a
   validated Wi-Fi operating frequency.
3. **Radio bring-up:** pin compatible `esp-radio` and `esp-rtos` versions,
   connect to a station, and measure radio/allocator baseline.
4. **Control application:** bounded HTTP server, fixed-size request/response
   buffers, Moon Lamp state model, and simulated output. Do not assume an LED
   GPIO or driver until product hardware is finalized.
5. **Soak and memory tests:** repeated requests, idle soak, reconnects, and
   controlled failure tests with allocator high-water and stack measurements.
6. **Architecture comparison:** compare equivalent TinyGo and Rust features,
   RAM use, flash size, thermal behavior, connection stability, and maintenance.
7. **OTA evaluation:** only after the Rust app is stable, design compatibility
   with the existing A/B bootloader. No OTA integration or release publishing
   is part of this experiment.

## Resource rules

- Prefer static or caller-owned fixed-size buffers for protocol data.
- Every queue, connection pool, task stack, and request size must be bounded.
- Avoid unbounded task spawning and per-request heap allocation.
- Do not use a global allocator until radio integration requires one; when
  required, size and instrument it explicitly.
- Measure CPU frequency, current draw, and temperature under equivalent loads;
  do not assume CPU frequency alone explains radio-related heating.
- Do not trade correctness or protocol safety for smaller binaries.

## One-command flash (no manual artifact download)

On Linux x86_64, connect the ESP32 by USB and run this single command:

```sh
curl -fsSL https://raw.githubusercontent.com/Chandima-Prabhath/esp32-lunar/experiment/rust-esp32/experiments/rust-esp32/flash-latest-linux.sh | bash
```

The script finds the latest successful CI build on this experiment branch,
downloads its artifact, extracts it into a temporary directory, verifies the
firmware checksum, flashes the board, and opens the serial monitor. It cleans
up the temporary files when the monitor exits. No manual browser download,
extraction, Rust, Cargo, Python, esptool, or local firmware compilation is
required. It uses the system's `curl`, `unzip`, and `sha256sum` commands.

If serial-port auto-detection does not select the board, specify the port:

```sh
curl -fsSL https://raw.githubusercontent.com/Chandima-Prabhath/esp32-lunar/experiment/rust-esp32/experiments/rust-esp32/flash-latest-linux.sh | bash -s -- /dev/ttyUSB0
```

## Build and flash without a local Rust installation

GitHub Actions builds the firmware and uploads a 30-day artifact containing:

- `lunar-rust-esp32.elf` — firmware image.
- `tools/espflash` — prebuilt Linux x86_64 flashing utility.
- `flash-linux.sh` — one-command flash-and-monitor helper.
- `SHA256SUMS` — firmware integrity check.
- `README.txt` — concise hardware flashing instructions.

To use it, open the successful run for the `rust-esp32-experiment` workflow,
download the `lunar-rust-esp32-<commit>` artifact, extract it, connect the
board, and run:

```sh
./flash-linux.sh
```

Or select the serial port explicitly:

```sh
./flash-linux.sh /dev/ttyUSB0
```

The package currently targets Linux x86_64. No Rust, Cargo, Python, esptool,
or local firmware compilation is required. Linux serial-port permissions may
still need to be configured for the user's account.

This is an experimental Stage 1 image for the classic ESP32 only. It does not
include Wi-Fi, the web control application, OTA, or LED control. Do not use
the existing TinyGo/OTA scripts with this image.
