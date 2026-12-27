# Repository architecture

## Device firmware

Rust is the only active device-firmware language. The Cargo workspace under `firmware/rust` contains portable domain logic and ESP32-specific adapters. Chip-family selection is explicit; board profiles own flash layout, crystal, pin routing and hardware revision facts.

## Host-side OTA tooling

The Go code retained under `tools/ota` and `ota/v2` runs on development/release machines and in CI only. It creates signed Rust OTA v2 release envelopes, manages the signing key and validates the shared wire format. It is not linked into device firmware. Keep the protocol format stable with the Rust compatibility tests.

## Delivery

The Cloudflare Worker serves only the Rust OTA v2 asset namespace on this branch. It does not hold the signing key and is not an OTA trust authority. Keep it as a stateless byte-delivery adapter until a simpler direct release endpoint is validated. It holds no signing key and does not determine firmware authenticity; the device trusts only the signed OTA v2 metadata.

## Branch safety

This cleanup is limited to `experiment/rust-esp32`. The historical `main` and `dev` branches are intentionally preserved. Do not merge this development branch into either without an explicit migration/release decision.
