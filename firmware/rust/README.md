# ESP32 Lunar Rust firmware

This is the sole device-firmware implementation for the Moon Lamp product. The workspace separates portable product logic (`lunar-core`) from ESP-HAL, Embassy, network, flash, board and control adapters.

## Implemented foundations

- `no_std` firmware on ESP-HAL with Embassy task scheduling and networking.
- Classic ESP32 Wi-Fi station, DHCP, reconnect backoff and bounded local HTTP control server.
- Power, brightness, steady/breathing/pulse scenes and HTML control panel. LED output is simulated until the physical interface is selected.
- Versioned settings records with redundant journal slots, readback and power-loss-safe commits.
- Explicit chip-family build features and board-specific profiles.
- Rust-native single-image update manifest parsing, domain-separated Ed25519 verification, key identifiers and a host release package tool. The old OTA v2 protocol remains only as temporary migration scaffolding.
- ESP-IDF partition-backed inactive-slot operations, readback verification, rollback-enabled bootloader packaging and emulator tests.

## OTA integration boundary

The Rust-native single-image manifest and host package tool are implemented, but the device network-to-flash updater is not complete. Remaining work includes bounded plain-HTTP transport, signed metadata preflight before erase, streaming image download, partition-derived inactive-slot selection, persistent anti-rollback, activation, recovery and first-boot health integration. The current Go v2 and Worker paths are provisional and will be retired after the replacement passes end-to-end tests.

The device transport will use plain HTTP for public firmware bytes. It carries no credentials or customer secrets. Network interception can cause denial of service or corrupt bytes; the signed manifest and image digest prevent unauthorised firmware installation. No certificate store, certificate-expiry check or trusted network clock is required.

## Host release tooling

The Rust host tool packages one ESP-IDF image and signs one canonical manifest. From `firmware/rust`, run:

```sh
cargo run --locked -p lunar-release -- package \
  path/to/lunar-rust-esp32.bin \
  boards/profiles/esp32-prototype.toml \
  43 1 development out/update-43
```

Set `LUNAR_OTA_SIGNING_KEY_HEX` to the 32-byte Ed25519 seed as 64 hex characters. The tool refuses to sign if its derived public key does not match the firmware trust anchor. Never commit the private key or expose it to ordinary CI. The Go v2 packager and Worker are temporary and will be removed after replacement validation.

## Hardware boundary

The classic ESP32 profile describes the hardware-confirmed 4 MiB prototype. ESP32-S3 is compile/emulator portability only, not an approved physical board. Customer onboarding, physical LED output, production credential protection, Secure Boot/flash encryption and long-duration reliability validation remain open. CI never flashes physical hardware.


## eFuse safety interlock

Physical irreversible eFuse programming is **disabled** in the checked-in policy at `security/efuse-policy.toml`. Normal builds do not compile a physical provisioning path. The separate `physical-efuse-provisioning` Cargo feature is additionally blocked by the build script unless the policy is deliberately changed and the exact acknowledgement environment variable is supplied. CI never supplies that acknowledgement and never enables the feature.

The `efuse-emulator-model` feature exercises the monotonic secure-version bit-count and downgrade decision using an in-memory software model. It performs no eFuse peripheral access and does not claim to validate ESP-IDF bootloader enforcement or physical fuse programming. Those require a separately approved hardware qualification step. Do not change the policy or burn fuses without explicit production authorization.
