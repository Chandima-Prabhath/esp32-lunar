# ESP32 Lunar — Rust firmware

Rust is the selected implementation for the Moon Lamp firmware. New firmware
features and architecture work belong in the Rust workspace; TinyGo is legacy
and is not the target for new development.

The active Rust workspace currently lives at
[`experiments/rust-esp32/`](experiments/rust-esp32/). Its CI builds the classic
ESP32 target and the ESP32-S3 portability target, runs portable domain tests,
boots both images in the Espressif emulator, and exercises ESP-IDF OTA rollback
and image confirmation.

## Current Rust capabilities

- `no_std` firmware using the Espressif HAL and Embassy async runtime.
- Classic ESP32 Wi-Fi station, DHCP, reconnect backoff, and local HTTP control
  application.
- Power, brightness, and steady/breathing/pulse scenes, with simulated output
  while the physical LED driver remains unselected.
- Versioned, journaled settings storage with readback and power-loss handling.
- Explicit MCU build features and board profiles, keeping chip-family support
  separate from board wiring.
- Portable OTA transaction logic with signed OTA v2 metadata, Ed25519
  verification, SHA-256 streaming, ESP image validation, inactive-slot writes,
  and readback verification.
- Rollback-enabled ESP-IDF bootloader packaging and emulator tests for
  unconfirmed-image rollback and successful confirmation.

## Work still required before production

Rust is the chosen direction, but the firmware is not yet a production release.
The remaining product work is to complete and validate:

1. **End-to-end OTA:** authenticated time bootstrap, certificate trust policy,
   HTTPS transport, signed metadata and image downloads, activation, reboot,
   and first-boot health confirmation. The portable OTA transaction is not yet
   connected to a network downloader.
2. **Customer onboarding:** replace prototype serial Wi-Fi provisioning with
   the intended credential-only onboarding flow.
3. **LED hardware:** implement the driver behind a board-independent output
   interface after the LED strip and electrical interface are finalized.
4. **Reliability and security:** persistent anti-rollback time/version state,
   credential protection, production Secure Boot and flash-encryption policy,
   and long-duration power/network testing.
5. **Manufacturing profiles:** validate each actual MCU, module, flash layout,
   board revision, crystal, and pin map before enabling that profile for
   signed releases.

Do not bypass certificate date validation or accept an unauthenticated clock
to make OTA appear functional. The HTTP Date parser is only a parser; it does
not authenticate time.

## Build and validation

Firmware builds are performed in GitHub Actions. No local Rust installation is
required. The Rust workflow produces a Linux flashing package and CI artifacts;
the one-command Linux flasher retrieves the latest successful CI package.

The current workflow is
[`.github/workflows/rust-experiment.yml`](.github/workflows/rust-experiment.yml).
The branch name remains `experiment/rust-esp32` while this migration is being
completed. CI success is not permission to flash hardware or publish a client
release.

## OTA delivery and release safety

The Rust release tooling currently reuses the repository's OTA v2 protocol and
host-side Go packager. This is build tooling, not a second firmware
implementation. The existing Cloudflare Worker remains a delivery component
until direct, authenticated HTTPS downloads from GitHub are implemented and
verified end to end.

The dedicated `rust-esp32-artifacts` branch contains immutable, SHA-256
manifested CI flashing packages for the one-command development flasher. These
are development build artifacts, not signed OTA releases and not client
firmware releases.

## Legacy implementation

The root-level TinyGo application and custom bootloader are retained as legacy
reference material while the Rust implementation replaces their product
capabilities. They are not the architecture for new work. They should only be
removed after the Rust replacements, migration tooling, and recovery path have
been validated; `main` and `dev` remain untouched during this migration.
