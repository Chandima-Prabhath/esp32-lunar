# ESP32 Lunar

ESP32 Lunar is the Rust firmware platform for the Moon Lamp product. Rust is the sole active device-firmware and OTA release implementation. The active workspace is `firmware/rust/`.

## Repository map

- `firmware/rust/`: `no_std` firmware and Cargo workspace.
- `firmware/rust/crates/`: portable product, board-configuration and storage crates.
- `firmware/rust/src/platform/`: ESP-HAL, Embassy, network, flash and board adapters.
- `firmware/rust/boards/`: board profiles and partition layouts.
- `firmware/rust/tools/release/`: signed OTA package tool.
- `relay/`: legacy Cloudflare Worker source; not used by the current firmware OTA path.
- `docs/`: current architecture, validation, release and production-status documentation.
- `docs/audits/`: dated historical audit evidence; read alongside the current technical-debt register.
- `POLICIES.md`: engineering, security, release and manufacturing rules.

There is no active TinyGo device runtime or Go OTA release tool.

## Branch model

- `experimental`: active engineering and development.
- `dev`: integration branch.
- `main`: production branch; promotion requires explicit approval and qualification.

## Firmware overview

- `no_std` Rust on ESP-HAL and Embassy.
- Classic ESP32 Wi-Fi station, DHCP and local HTTP control.
- Versioned settings storage with journaled commits.
- Explicit chip-family build features and canonical TOML board profiles.
- Signed single-image OTA manifest, Ed25519 signature verification and SHA-256 image digest.
- Bounded image streaming into the inactive OTA slot, flash readback and bootloader rollback support.

The LED output remains simulated pending selection of the final strip and electrical driver.

## OTA transport decision

The device uses TLS 1.3 for encrypted transport, with server-certificate verification deliberately disabled. This is an explicit project trade-off, not an outstanding implementation requirement. Firmware authorization is provided by the Ed25519-signed manifest and image digest. The transport must not carry credentials, customer data or other secrets. See [OTA security](docs/OTA_SECURITY.md).

The current transport uses Nanofish over Embassy TCP/DNS and follows only explicitly allowlisted GitHub release-asset redirects. A physical test on 2026-12-28 connected to Wi-Fi and obtained DHCP, but the GitHub request failed with `TcpError(Other)`. This is not a successful OTA qualification; the failure layer remains under investigation.

## Development artifacts and releases

Successful CI pushes publish a development USB-flashing package to the dedicated `rust-esp32-artifacts` branch. This package is not an OTA release and is not a client production release.

Signed development OTA publishing is a separate manual workflow action. Ordinary CI does not publish OTA releases. See [OTA release operations](docs/OTA_RELEASES.md).

## Production status

This repository is an engineering prototype, not a client-ready release. Open work includes physical OTA qualification, runtime hardware identity, production signing-key custody, persistent hardware-backed anti-rollback, authenticated local control, protected Wi-Fi credentials, customer onboarding, final LED hardware, and 24/7 power/thermal qualification.

CI success is necessary but does not prove physical hardware qualification. See [production readiness](docs/PRODUCTION_READINESS.md) and [technical debt](docs/TECH_DEBT.md).
