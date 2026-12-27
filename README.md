# ESP32 Lunar

ESP32 Lunar is the firmware platform for the Moon Lamp product. **Rust is the sole device-firmware implementation.** The active firmware workspace is `firmware/rust/`; new device features, hardware support, tests and architecture work belong there.

## Repository layout

- `firmware/rust/`: `no_std` ESP32 firmware and Cargo workspace.
- `firmware/rust/crates/lunar-core`: portable product and OTA domain logic.
- `firmware/rust/src/platform`: ESP-HAL, Embassy, chip and board adapters.
- `firmware/rust/boards`: partition layouts and explicit hardware profiles.
- `ota/v2`: shared, versioned OTA descriptor, compatibility and image protocol.
- `tools/ota` and `ota/v2`: Go host-side signing, release packaging and protocol validation. This tooling does not run on the device.
- `relay`: Cloudflare delivery Worker for the Rust OTA v2 namespace.
- `.github/workflows/rust-firmware.yml`: firmware build, package, emulator and OTA rollback CI.

The Rust branch contains no legacy device runtime or TinyGo build system. The historical `main` and `dev` branches are intentionally preserved as the recovery/reference path until a separately approved migration.

## Firmware foundations

- `no_std` Rust firmware using ESP-HAL and Embassy.
- Classic ESP32 Wi-Fi station, DHCP, reconnect backoff and local HTTP control application.
- Power, brightness, steady/breathing/pulse scenes; LED output remains simulated pending final hardware selection.
- Versioned journaled settings with readback and power-loss-safe commits.
- Explicit MCU build features and board profiles.
- Signed OTA v2 parsing and verification, Ed25519, SHA-256, ESP image validation, inactive-slot operations and readback checks.
- Rollback-enabled ESP-IDF bootloader packaging plus emulator coverage for rollback and first-boot confirmation.

## Project policies

Repository-wide safety, security, release and manufacturing rules are defined in [POLICIES.md](POLICIES.md). This is the authoritative policy document; changes to it trigger CI.

## Production readiness

This branch is the Rust development line, not a client production release. Before production OTA or manufacturing, finish and validate:

1. Authenticated time bootstrap, certificate roots/hostname policy, HTTPS transport, signed metadata/image download and end-to-end OTA activation.
2. Persistent anti-rollback state and first-boot health confirmation integrated with the real update flow.
3. Customer Wi-Fi onboarding that replaces prototype serial provisioning.
4. Physical LED driver after the strip and electrical interface are finalized.
5. Credential protection, Secure Boot/flash-encryption manufacturing policy and 24/7 power/network reliability testing.
6. Each physical MCU/module/flash/board profile. ESP32-S3 is currently an emulator portability target, not an approved physical profile.

Never weaken TLS certificate date validation or trust an unauthenticated network clock. The HTTP Date parser does not authenticate time.

## Build and CI

GitHub Actions builds the firmware and creates a Linux flashing package; a local Rust toolchain is not required for the normal development flash workflow. CI caches the Xtensa toolchain, Cargo build outputs and ESP-IDF bootloader builder outputs. Routine pushes run classic ESP32 tests and OTA rollback emulation; ESP32-S3 portability validation is available through manual workflow dispatch. See [docs/CI.md](docs/CI.md).

The workflow publishes development flashing artifacts to the dedicated `rust-esp32-artifacts` branch for the one-command flasher. These are not signed OTA releases or client releases.

The active working branch remains `experiment/rust-esp32`. CI success does not authorize physical flashing, deployment or production release. `main` and `dev` are not changed by this development branch.

## OTA delivery

The Go host-side release tool signs the shared OTA v2 format using the external `OTA_PRIVATE_KEY`; the matching public key is committed in `ota/pubkey.go`. The Cloudflare Worker currently provides the `/rust-v2/` delivery namespace. Keep this relay until the device has a fully validated direct HTTPS downloader end to end.
