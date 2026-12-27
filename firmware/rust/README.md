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

The portable OTA transaction and flash adapter exist, but the network-to-flash updater is not complete. Production OTA still requires bounded HTTP transport, signed metadata preflight before erase, streaming image download and activation, hardware-backed anti-rollback state, signing-key lifecycle controls, and first-boot health confirmation. Firmware authenticity is based on the embedded Ed25519 release-verification key, not public CA certificates.

The OTA transport carries no credentials. HTTP interception can cause denial of service or corrupt bytes, but the signed metadata and image digest prevent unauthorised firmware installation. TLS may be added as optional defence in depth, not as the firmware trust anchor.

## Host release tooling

`go run ./tools/ota release-rust-v2` packages a standard ESP-IDF image into both OTA slots and signs the shared OTA v2 metadata envelope. This is host-side release tooling; device firmware is Rust. The Worker serves `/rust-v2/latest/metadata.bin` and `/rust-v2/vN/app-a.bin` / `app-b.bin`. Keep the private signing key outside the repository and firmware.

## Hardware boundary

The classic ESP32 profile describes the hardware-confirmed 4 MiB prototype. ESP32-S3 is compile/emulator portability only, not an approved physical board. Customer onboarding, physical LED output, production credential protection, Secure Boot/flash encryption and long-duration reliability validation remain open. CI never flashes physical hardware.


## eFuse safety interlock

Physical irreversible eFuse programming is **disabled** in the checked-in policy at `security/efuse-policy.toml`. Normal builds do not compile a physical provisioning path. The separate `physical-efuse-provisioning` Cargo feature is additionally blocked by the build script unless the policy is deliberately changed and the exact acknowledgement environment variable is supplied. CI never supplies that acknowledgement and never enables the feature.

The `efuse-emulator-model` feature exercises the monotonic secure-version bit-count and downgrade decision using an in-memory software model. It performs no eFuse peripheral access and does not claim to validate ESP-IDF bootloader enforcement or physical fuse programming. Those require a separately approved hardware qualification step. Do not change the policy or burn fuses without explicit production authorization.
