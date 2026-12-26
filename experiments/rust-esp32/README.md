# ESP32 Lunar — Rust experiment

This isolated experiment evaluates a `no_std` Rust firmware path. The current
classic ESP32 prototype remains the hardware reference; ESP32-S3 is now an
additional compile-and-emulator target, not yet a selected physical board. It does not replace the TinyGo firmware,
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
- `embassy-executor = 0.10.0` for RTOS task scheduling.
- `embassy-net = 0.9.0` for bounded, allocation-free IPv4/DHCP networking.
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
   access points. This stage deliberately did not associate with a network.
4. **Station and DHCP bring-up:** collect Wi-Fi credentials at runtime over the
   USB-UART console, associate in station mode, obtain DHCP configuration,
   report RSSI/IP/gateway/DNS and heap high-water, and retry after disconnects.
   Serial provisioning is a temporary engineering test path, not the final
   customer onboarding experience.
5. **Network lifecycle:** use capped exponential reconnect backoff, confirm a
   connection is stable before resetting backoff, monitor RSSI while connected,
   and continuously observe DHCP/link state and heap high-water. Keep discovery
   scans out of the normal boot path; association uses the configured SSID.
6. **Local control application:** serve the same bounded HTTP interface as the
   TinyGo firmware: power, 0–100% brightness, steady/breathing/pulse scenes,
   state JSON, and a browser UI. Use one TCP socket and fixed buffers; output is
   simulated until the product LED driver is finalized.
7. **Portability foundation:** build the classic ESP32 and ESP32-S3 with explicit
   chip features; run shared domain tests on the host and boot both merged images
   in Espressif's emulator. The Wi-Fi/IPv4 adapter now owns radio startup,
   controller lifecycle, DHCP stack, reconnect task and link telemetry; its
   retry policy is a pure, host-tested core component.
8. **Customer provisioning:** replace the temporary serial prompt with a
   protected captive portal. Credentials must remain runtime data, never build
   secrets or strings embedded in public firmware.
9. **Soak and memory tests:** repeated requests, idle soak, reconnects, and
   controlled failure tests with allocator high-water and stack measurements.
10. **Architecture comparison:** compare equivalent TinyGo and Rust features,
   RAM use, flash size, thermal behavior, connection stability, and maintenance.
11. **OTA evaluation:** the classic ESP32 package uses an ESP-IDF
    second-stage bootloader built from source with application rollback enabled.
    CI now runs a two-boot emulator regression using that exact packaged
    bootloader: it starts an unconfirmed `ota_0` candidate, preserves the
    bootloader's pending-verification state, restarts, and asserts that the
    factory image runs. The Rust `esp-bootloader-esp-idf` dependency exposes
    OTA slot and image-state APIs behind its `unstable-hal` feature.
    The portable core now defines a bounded OTA transaction: authenticate a
    canonical release descriptor, reject incompatible device/channel/layout
    targets before erase, stream in fixed 1 KiB chunks, hash both incoming and
    flash-readback bytes, validate the installed ESP image, and only then
    activate the inactive slot. Host tests cover preflight ordering, inactive
    slot enforcement, size limits and digest failure. The hardware crypto,
    network and flash adapters are not connected yet, so OTA download/activation
    remains disabled. Application-controlled confirmation now runs only after
    the configuration read succeeds and the
    network adapter plus HTTP/output tasks have started. CI verifies both the
    healthy-image confirmation path and the unconfirmed-image rollback path
    with the packaged bootloader. DHCP and Internet access are not prerequisites
    for confirmation. Before enabling OTA downloads, add `ota_0`/`ota_1`
    alternation and interrupted-update tests. eFuse anti-rollback remains
    disabled.

## Resource and security rules

- Wi-Fi requires a dynamic allocator and a preemptive scheduler; both are
  initialized before the radio driver.
- The allocator remains split into bounded 64 KiB reclaimed-RAM and 36 KiB
  additional regions. Heap current usage, free capacity, and high-water usage
  are printed at each bring-up stage.
- Embassy-net is configured without its heap-allocation feature. Its socket
  resources are statically provisioned; DHCP and DNS each receive one slot.
- UART credential buffers are fixed-size, bounded to the Wi-Fi protocol limits,
  not echoed by firmware, cleared with volatile writes after configuration,
  and never logged.
  Credentials and lamp settings are stored in the reserved configuration sector.
- Access-point discovery scans are excluded from the normal boot path; the
  station driver associates directly with the configured SSID. Keep diagnostic
  scans bounded and opt-in if they are reintroduced for troubleshooting.
- Reconnection uses exponential backoff from 2 to 60 seconds. A link must
  remain connected for 60 seconds before the retry delay resets.
- While connected, RSSI is sampled every 30 seconds. DHCP configuration and
  allocator high-water are reported every 30 seconds; loss of configuration
  returns the monitor to its bounded acquisition wait.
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
a CI-built ESP-IDF 6.1 second-stage bootloader configured for the prototype's
confirmed 40 MHz crystal with application rollback enabled, and the
prebuilt flasher. ESP-IDF 6.1 leaves a new OTA image pending until the
application confirms it after startup health checks. The bootloader is generated
from the pinned espflash builder revision; CI verifies the generated sdkconfig
contains `CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=y` before packaging it. It verifies package
checksums, flashes the board, and opens the interactive serial monitor. The
monitor receives keyboard input through `/dev/tty`, even though the installer
itself is piped into Bash. After boot, enter the SSID and WPA2 password when
prompted. The firmware does not echo or print either credential. This temporary
engineering prompt is not the final customer onboarding flow.

The one-command installer does not use the private GitHub Actions
artifact-download endpoint, require a GitHub token, or need manual extraction.
Temporary files are cleaned up when the command exits.

Requirements are standard Linux x86_64 utilities: `bash`, `curl`, `sed`,
`head`, `mktemp`, and `sha256sum`. Linux serial-port permissions may still
need to be configured for the user's account.

## Build package

CI also uploads a 30-day Actions artifact for convenient authenticated
downloads. It contains the ELF, rollback-enabled 40 MHz bootloader, espflash configuration,
prebuilt `tools/espflash`, `flash-linux.sh`, checksums, and a short README.
The one-command installer does not depend on that artifact.

The current experimental firmware targets the classic ESP32 prototype and
also builds for ESP32-S3 in emulation. It collects credentials at runtime over
UART, connects to Wi-Fi, obtains DHCP configuration, and serves a local
browser-based Moon Lamp control interface. Power, brightness,
and steady/breathing/pulse scenes are implemented with a simulated output; no
LED GPIO or electrical interface is assumed. OTA is not implemented. Credentials and lamp settings are persisted in the reserved configuration sector; subsequent boots reconnect without prompting. The development prototype stores credentials in plain flash (no encryption). The record is versioned and CRC-checked, and the dedicated configuration partition uses a two-slot journal: the inactive sector is erased and written, read back, then committed with a final marker. A power interruption during a save leaves the previous committed record available. Earlier experimental records at 0xA000 are read once and migrated; all subsequent writes use the journal. Do not use the existing TinyGo/OTA scripts with this image.


## Multi-chip portability foundation

The firmware now has an explicit chip-selection feature. The same application
source is built separately for the classic ESP32 and ESP32-S3:

```sh
cargo -Z build-std=core,alloc build --release --target xtensa-esp32-none-elf --no-default-features --features chip-esp32
cargo -Z build-std=core,alloc build --release --target xtensa-esp32s3-none-elf --no-default-features --features chip-esp32s3
```

Both chips use the Xtensa architecture, but they have distinct Rust target
triples as well as distinct HAL, radio, allocator, RTOS and bootloader chip
features. The build matrix selects both explicitly.
The build rejects selecting both chips or selecting neither. ESP32-S3 is
currently a compile/emulator target; no physical S3 board profile or pin
mapping has been approved.

### Portable application core

`crates/lunar-core` is a `no_std`, host-testable library with no ESP-HAL,
radio, flash or GPIO dependencies. It owns lamp state and rendering rules,
firmware/device compatibility checks, the versioned configuration record
codec, and the `ConfigStore` interface. The ESP flash implementation lives in
`src/storage.rs` and implements that interface; control logic consumes the
interface rather than manipulating flash directly.

This is the beginning of the hardware boundary, not the final abstraction.
The persistence and network boundaries are now in place. `src/platform/network.rs`
contains the ESP-radio and Embassy-net adapter; application startup receives a
network stack without depending on radio-controller types. Reconnect timing is
owned by `lunar-core` and covered by native tests. Remaining work includes
board-specific UART/pin initialization, clock and output adapters, and explicit
board-profile-driven flash geometry. Board pin assignments and flash geometry
must come from selected board profiles, never from product logic.

### Emulator CI

GitHub Actions builds both chip variants, creates merged ESP-IDF-format flash
images with pinned `espflash` 4.6.0, and boots each image in Espressif
`esp-emu` 1.6.0. The smoke test checks that the real ROM/bootloader path
reaches the firmware's first-boot configuration stage. It does not inject or
store customer Wi-Fi credentials.

The emulator supports classic ESP32 and ESP32-S3, including UART, GPIO,
timers, flash and 2.4 GHz Wi-Fi. It is suitable for CPU/boot, peripheral and
software integration checks, but emulator success does not replace physical
validation of RF performance, power, thermal behaviour, board wiring or
flash endurance. The next emulator stage should exercise connection failure/recovery and the
HTTP control plane, rather than stopping at the boot banner.

Board metadata is maintained under `boards/profiles/`. The ESP32 prototype
profile records only confirmed facts. The ESP32-S3 profile is explicitly
emulator-only until an actual module/board and its flash/pin configuration
are selected.
