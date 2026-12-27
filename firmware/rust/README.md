# ESP32 Lunar Rust firmware

This is the sole device-firmware implementation for the Moon Lamp product. The workspace separates portable product logic (`lunar-core`) from ESP-HAL, Embassy, network, flash, board and control adapters.

## Implemented foundations

- `no_std` firmware on ESP-HAL with Embassy task scheduling and networking.
- Classic ESP32 Wi-Fi station, DHCP, reconnect backoff and bounded local HTTP control server.
- Power, brightness, steady/breathing/pulse scenes and HTML control panel. LED output is simulated until the physical interface is selected.
- Versioned settings records with redundant journal slots, readback and power-loss-safe commits.
- Explicit chip-family build features and board-specific profiles.
- OTA v2 parsing, compatibility checks, domain-separated Ed25519 verification, streaming SHA-256, ESP image validation and bounded OTA transaction state machine.
- ESP-IDF partition-backed inactive-slot operations, readback verification, rollback-enabled bootloader packaging and emulator tests.

## OTA integration boundary

The portable OTA transaction and flash adapter exist, but the network-to-flash updater is not complete. Production OTA still requires authenticated replay-resistant time, a complete certificate and hostname trust policy, bounded HTTPS transport, metadata and hardware/channel/version checks before erase, image download and activation, persistent anti-rollback state, and first-boot health confirmation.

A plain HTTP Date header or unauthenticated NTP response is not trusted time. Do not weaken certificate date checks or use a network-provided date without an independent signature bound to a fresh device challenge.

## Host release tooling

`go run ./tools/ota release-rust-v2` packages a standard ESP-IDF image into both OTA slots and signs the shared OTA v2 metadata envelope. This is host-side release tooling; device firmware is Rust. The Worker serves `/rust-v2/latest/metadata.bin` and `/rust-v2/vN/app-a.bin` / `app-b.bin`. Keep the private signing key outside the repository and firmware.

## Hardware boundary

The classic ESP32 profile describes the hardware-confirmed 4 MiB prototype. ESP32-S3 is compile/emulator portability only, not an approved physical board. Customer onboarding, physical LED output, production credential protection, Secure Boot/flash encryption and long-duration reliability validation remain open. CI never flashes physical hardware.
