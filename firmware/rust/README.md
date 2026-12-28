# ESP32 Lunar Rust firmware

This is the sole active device-firmware implementation for the Moon Lamp product. The workspace separates portable product logic from ESP-HAL, Embassy, network, flash, board and control adapters.

## Implemented foundations

- `no_std` firmware using ESP-HAL and Embassy.
- Classic ESP32 Wi-Fi station, DHCP, reconnect backoff and bounded local HTTP control server.
- Power, brightness and steady/breathing/pulse scenes; LED output remains simulated pending final hardware selection.
- Versioned settings records with redundant journal slots, readback and power-loss-aware commits.
- Explicit chip-family build features and canonical TOML board profiles.
- Rust-native signed single-image OTA manifest schema v2 and host release package tool.
- Nanofish no_std HTTP client over TLS 1.3; certificate verification is deliberately disabled by project decision.
- Inactive-slot flash operations, readback verification, rollback-enabled bootloader packaging and emulator tests.
- Allocation-free structured UART logging.

## OTA behavior

The classic ESP32 platform downloads public GitHub Release assets directly. It follows only HTTPS redirects to explicitly allowlisted GitHub release-asset hosts. The device verifies the embedded Ed25519 release key, performs compatibility preflight, validates response framing and streams image chunks into the inactive-slot transaction. The transaction verifies length, digest, flash readback and ESP image structure before activation.

TLS encrypts transport but does not authenticate the server. This is intentional. The OTA path must not carry credentials or customer secrets. Firmware authenticity is provided by the signed manifest and image digest.

Development OTA is manually triggered by holding BOOT/GPIO0 for three seconds after Wi-Fi connects. The current physical test on 2026-12-28 connected to Wi-Fi and obtained DHCP, but the GitHub request failed with `TcpError(Other)`; end-to-end OTA is not yet qualified.

The current prototype has no qualified physical board-revision reader. Development OTA uses revision 0 only as an explicit unknown-revision sentinel for the exact `esp32-prototype` profile. MCU package/revision, flash capacity and runtime partition table checks are still applied.

## One-command development flashing

On Linux x86_64:

```sh
curl -fsSL https://raw.githubusercontent.com/Chandima-Prabhath/esp32-lunar/experimental/firmware/rust/flash-latest.sh | bash
```

To select the serial port:

```sh
curl -fsSL https://raw.githubusercontent.com/Chandima-Prabhath/esp32-lunar/experimental/firmware/rust/flash-latest.sh | bash -s -- /dev/ttyUSB0
```

The script fetches the package from `rust-esp32-artifacts`, verifies `SHA256SUMS` and runs the bundled `espflash`. Review the script before piping a remote script into a shell.

## Host release tooling

See [release tool documentation](tools/release/README.md) and [OTA release operations](../../docs/OTA_RELEASES.md). Never commit or expose the development signing seed. Stable package generation remains disabled.

## Hardware and safety boundaries

The classic ESP32 profile describes the current 4 MiB prototype. ESP32-S3 is compile/emulator portability only, not approved physical hardware. Customer onboarding, physical LED output, production credential protection and long-duration reliability remain open.

Physical eFuse programming is disabled by policy. The software-only emulator model does not access physical eFuse hardware. Never change the policy or burn fuses without explicit approval.
