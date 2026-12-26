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
- `esp-radio = 1.0.0-rc.0` for classic ESP32 Wi-Fi; this release candidate
  explicitly targets ESP-HAL 1.3.
- `esp-rtos = 0.5.0` for the preemptive scheduler and Embassy executor.
- `esp-alloc = 0.12.0` for bounded heap regions and high-water instrumentation.
- `embassy-executor = 0.10.0` for the RTOS main-task interface.
- Espressif's Xtensa Rust toolchain for `xtensa-esp32-none-elf`.
- `esp-println = 0.19.0` for UART diagnostics; temporary for bring-up.
- `esp-bootloader-esp-idf = 0.7.0` for the ESP-IDF-compatible app descriptor
  and linker/bootloader integration.
- Nightly Cargo `build-std` compiles `core` for Xtensa in CI.

The existing ESP32 is revision 3.1, which meets esp-hal's documented minimum
revision 3.0 for the classic ESP32. Its crystal has been confirmed as 40 MHz.

## Milestones

1. **HAL bring-up:** cross-compile, initialize the chip, and print a UART
   banner. No hardware flashing is performed by CI.
2. **Low-power baseline:** explicitly configure 80 MHz and use interrupt-driven
   idle instead of a permanent busy-spin. This is a baseline, not yet a
   validated Wi-Fi operating frequency.
3. **Radio bring-up:** initialize the Wi-Fi driver only after starting its
   required RTOS scheduler; report bounded heap usage; scan at most 16 nearby
   access points. This stage deliberately does not associate with a network.
4. **Secure station provisioning:** introduce a runtime credential path so
   customer SSIDs/passwords are not compiled into, or published alongside,
   public firmware images. Then connect in station mode and validate DHCP.
5. **Control application:** bounded HTTP server, fixed-size request/response
   buffers, Moon Lamp state model, and simulated output. Do not assume an LED
   GPIO or driver until product hardware is finalized.
6. **Soak and memory tests:** repeated requests, idle soak, reconnects, and
   controlled failure tests with allocator high-water and stack measurements.
7. **Architecture comparison:** compare equivalent TinyGo and Rust features,
   RAM use, flash size, thermal behavior, connection stability, and maintenance.
8. **OTA evaluation:** only after the Rust app is stable, design compatibility
   with the existing A/B bootloader. No OTA integration or release publishing
   is part of this experiment.

## Resource rules

- Wi-Fi requires a dynamic allocator and a preemptive scheduler; both are
  initialized before the radio driver.
- The allocator is split into bounded 64 KiB reclaimed-RAM and 36 KiB
  additional regions. Heap current usage, free capacity, and high-water usage
  are printed before and after radio initialization and scanning.
- The access-point scan is capped at 16 results and its result vector is
  released before the final heap report.
- Measure actual station-mode memory on the prototype; upstream figures vary
  by radio release, target, controller configuration, and workload.
- Prefer static or caller-owned fixed-size buffers for protocol data.
- Every queue, connection pool, task stack, and request size must be bounded.
- Avoid unbounded task spawning and per-request heap allocation.
- Measure CPU frequency, current draw, and temperature under equivalent loads;
  do not assume CPU frequency alone explains radio-related heating.
- Do not trade correctness or protocol safety for smaller binaries.

## One-command flash (Linux x86_64)

Connect the ESP32 by USB and run:

```sh
curl -fsSL https://raw.githubusercontent.com/Chandima-Prabhath/esp32-lunar/experiment/rust-esp32/experiments/rust-esp32/flash-latest-linux.sh | bash
```

To specify the serial port:

```sh
curl -fsSL https://raw.githubusercontent.com/Chandima-Prabhath/esp32-lunar/experiment/rust-esp32/experiments/rust-esp32/flash-latest-linux.sh | bash -s -- /dev/ttyUSB0
```

The installer finds the latest successful CI build, downloads the firmware,
a pinned ESP-IDF second-stage bootloader configured for the prototype's
confirmed 40 MHz crystal, and the prebuilt flasher. It verifies package
checksums, flashes the board, and opens the serial monitor. The custom
bootloader avoids relying on espflash's runtime crystal-frequency estimate,
which reported 26 MHz on this 40 MHz prototype. The installer does not use the
private GitHub Actions artifact-download endpoint, require a GitHub token, or
need manual extraction. Temporary files are cleaned up when the command exits.

Requirements are standard Linux x86_64 utilities: `bash`, `curl`, `sed`,
`head`, `mktemp`, and `sha256sum`. Linux serial-port permissions may still
need to be configured for the user's account.

## Build package

CI also uploads a 30-day Actions artifact for convenient authenticated
downloads. It contains the ELF, 40 MHz bootloader, espflash configuration,
prebuilt `tools/espflash`, `flash-linux.sh`, checksums, and a short README.
The one-command installer does not depend on that artifact.

This is an experimental Stage 2 image for the classic ESP32. It initializes
the Wi-Fi radio and performs a bounded scan, but does not connect to an AP,
provide IP networking, run the web control application, perform OTA, or
control LEDs. No customer Wi-Fi credentials are included. Do not use the
existing TinyGo/OTA scripts with this image.
