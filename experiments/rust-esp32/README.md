# Rust ESP32 experiment

The Rust experiment is being developed alongside the existing TinyGo firmware. It separates product behavior from ESP32 hardware adapters, targets the classic ESP32 prototype and ESP32-S3 emulator, and validates rollback behavior with the Espressif emulator.

## OTA implementation status

The portable OTA implementation now contains:
- A bounded-memory transaction state machine that authenticates, preflights, streams, hashes, reads back, validates, and only then activates the inactive slot.
- A parser for the repository's existing OTA v2 signed metadata envelope. Its 192-byte canonical descriptor, 268-byte envelope, reserved bytes, MCU identities, and domain-separated signing payload match the Go release tooling under `ota/v2`.
- Real no_std Ed25519 signature verification and streaming SHA-256 implementations, tested against RFC 8032 and NIST known-answer vectors. The embedded verification key is the public key already used by the Go release tooling; no signing key is included.
- A partition-backed ESP-IDF flash adapter that selects the inactive OTA slot through the bootloader library, respects flash encryption, enforces 16-byte writes, and activates only after validation.
- Host tests for descriptor round trips, strict metadata framing, reserved bytes, cryptographic known-answer vectors, ESP image validation, short network reads, aligned writes, and readback integrity.

**Important:** This is still not an end-to-end device OTA updater. HTTPS transport, trusted-time bootstrap, metadata/image download, and first-boot confirmation still need to be connected. Device OTA remains disabled until those pieces and the full emulator update lifecycle are complete.

The separate host command `go run ./tools/ota release-rust-v2` packages a standard ESP-IDF image into two identical OTA-slot images and signs the shared OTA v2 metadata envelope. It intentionally does not insert the legacy TinyGo image descriptor or relocate the image. The relay routes are `/rust-v2/latest/metadata.bin` and `/rust-v2/vN/app-a.bin` / `app-b.bin`. Packaging requires the external `OTA_PRIVATE_KEY` and a matching committed public key.

The classic ESP32 prototype uses a 4 MiB custom partition layout with factory plus two 1.125 MiB OTA slots and a rollback-enabled ESP-IDF bootloader. CI verifies emulator rollback of an unconfirmed image and persistence of a confirmed candidate. No physical board is flashed by CI.
