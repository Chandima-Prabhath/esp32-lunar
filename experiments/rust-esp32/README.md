# Rust ESP32 experiment

The Rust experiment is being developed alongside the existing TinyGo firmware. It separates product behavior from ESP32 hardware adapters, targets the classic ESP32 prototype and ESP32-S3 emulator, and validates rollback behavior with the Espressif emulator.

## OTA implementation status

The portable OTA core now contains:
- A bounded-memory transaction state machine that authenticates, preflights, streams, hashes, reads back, validates, and only then activates the inactive slot.
- A parser for the repository's existing OTA v2 signed metadata envelope. Its 192-byte canonical descriptor, 268-byte envelope, reserved bytes, MCU identities, and domain-separated signing payload match the Go release tooling under `ota/v2`.
- Real no_std Ed25519 signature verification and streaming SHA-256 implementations, tested against RFC 8032 and NIST known-answer vectors. The embedded verification key is the public key already used by the Go release tooling; no signing key is included.
- Host tests for descriptor round trips, strict metadata framing, reserved bytes, cryptographic known-answer vectors, and streaming hash equivalence.

**Important:** This does not yet constitute an end-to-end device OTA updater. The authenticated metadata and cryptographic primitives are now real, but HTTPS transport, device identity mapping, ESP flash streaming, ESP image validation, and OTA slot activation still need to be connected to the transaction on the target. Device OTA remains disabled until those adapters and the full emulator update lifecycle are complete.

The classic ESP32 prototype uses a 4 MiB custom partition layout with factory plus two 1.125 MiB OTA slots and a rollback-enabled ESP-IDF bootloader. CI verifies emulator rollback of an unconfirmed image and persistence of a confirmed candidate. No physical board is flashed by CI.
