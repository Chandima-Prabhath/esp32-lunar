# Repository architecture

## Active firmware

Rust is the sole active device-firmware implementation. The Cargo workspace is under `firmware/rust/`.

- `crates/lunar-core`: portable product, manifest, compatibility and OTA transaction logic.
- `crates/lunar-board-config`: canonical board-profile parsing and generated build identity.
- `crates/lunar-storage`: portable storage abstractions and persistence logic.
- `src/platform`: ESP-HAL/Embassy adapters for board identity, Wi-Fi, flash and OTA.
- `tools/release`: host-side signed OTA package creation.
- `boards/`: hardware profiles and partition tables.

The classic ESP32 4 MiB prototype is the current physical target. ESP32-S3 is a compile/emulator portability target only; it is not an approved physical board.

## OTA architecture

The active protocol is Rust-native signed single-image OTA manifest schema v2. The device downloads public GitHub Release assets directly over TLS 1.3, verifies the Ed25519-signed manifest and image digest, checks device compatibility, streams into the inactive slot, reads the image back, validates it and activates it under bootloader rollback protection.

TLS server-certificate and hostname verification are deliberately disabled by project decision. TLS is encrypted transport only; the signed manifest is the firmware authorization boundary. See [OTA architecture](OTA_ARCHITECTURE.md) and [OTA security](OTA_SECURITY.md).

The Cloudflare Worker in `relay/` is legacy code and is not used by the current firmware transport. Do not deploy or reintroduce it as part of ordinary firmware work.

## Branch boundaries

- `experimental` is the active engineering branch.
- `dev` is the integration branch.
- `main` is production-only and must not receive experimental work without explicit approval.

This document describes the repository at the `experimental` branch. Do not infer branch status from older audit reports.

## Customer Wi-Fi provisioning

The temporary setup AP and its DHCP, captive-DNS and HTTP services are isolated in `src/platform/provisioning.rs`. The AP uses a shared WPA2-Personal key and is enabled only when no credentials exist or station recovery is required. The portal accepts Wi-Fi credentials only; it does not expose the control dashboard or OTA. The network supervisor persists replacement credentials only after station association and DHCP succeed. See [Wi-Fi onboarding](WIFI_ONBOARDING.md).
