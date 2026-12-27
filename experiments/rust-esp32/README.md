# ESP32 Lunar Rust firmware

This is the selected firmware implementation for the Moon Lamp product. It is
no longer being developed as a language comparison. Product features and
architecture work should be implemented here.

The workspace separates portable product logic (`lunar-core`) from ESP32 HAL,
network, flash, board, and control adapters. CI targets the classic ESP32
prototype and builds/emulates ESP32-S3 as a portability check.

## Implemented foundations

- `no_std` firmware on ESP-HAL with Embassy task scheduling and networking.
- Classic ESP32 Wi-Fi station, DHCP, reconnect backoff, and a bounded local HTTP
  control server.
- Power, brightness, steady/breathing/pulse scenes, and an HTML control panel.
  LED output remains simulated until the physical LED interface is selected.
- Bounded, versioned settings records with redundant journal slots, readback,
  and power-loss-safe commit semantics.
- Explicit chip-family build features and board-specific profiles.
- OTA v2 descriptor and envelope parsing, exact compatibility checks,
  domain-separated Ed25519 signature verification, streaming SHA-256,
  standard ESP image validation, and a bounded OTA transaction state machine.
- ESP-IDF partition-backed inactive-slot operations, readback verification,
  rollback-enabled bootloader packaging, and emulator tests for rollback and
  successful first-boot confirmation.

## OTA: current boundary

The portable OTA transaction and flash adapter are implemented, but the
network-to-flash updater is not yet complete. The following pieces must be
connected and tested before enabling device OTA:

- A challenge-authenticated, replay-resistant time bootstrap. A plain HTTP
  Date header or unauthenticated NTP response is not a trusted clock.
- A complete certificate trust policy for every allowed GitHub delivery host,
  including chain validation and hostname verification.
- HTTPS GET transport with bounded TLS record/socket buffers and strict HTTP
  framing, redirect, and signed-object length validation.
- Metadata authentication and hardware/channel/version checks before erase.
- Streaming image download, inactive-slot write, flash readback verification,
  activation, reboot, and rollback confirmation.
- Persistent anti-rollback state that survives power loss and reboot.

The TLS cryptographic backend and trusted-clock interface are groundwork only;
they do not constitute an OTA transport. Do not weaken certificate date checks
or trust a network-provided date without an independent signature bound to a
fresh device challenge.

## Host release tooling

`go run ./tools/ota release-rust-v2` packages a standard ESP-IDF image into
both OTA slots and signs the shared OTA v2 metadata envelope. This is host-side
release tooling; the firmware itself is Rust. The relay paths are
`/rust-v2/latest/metadata.bin` and `/rust-v2/vN/app-a.bin` /
`app-b.bin`. Signing requires the external `OTA_PRIVATE_KEY` and a matching
committed public key. Never place the private key in firmware or the Worker.

## Hardware and production boundary

The classic ESP32 profile describes the hardware-confirmed 4 MiB prototype and
uses a rollback-enabled ESP-IDF bootloader. The ESP32-S3 profile is an emulator
target only; it is not an approved physical board profile.

Customer Wi-Fi onboarding, physical LED output, production credential
protection, Secure Boot/flash-encryption provisioning, and long-duration
24/7 reliability validation remain open. CI does not flash physical hardware.
A successful build or emulator run does not authorize a production release.
