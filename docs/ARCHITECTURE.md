# Repository architecture

## Device firmware

Rust is the only active device-firmware language. The Cargo workspace under `firmware/rust` contains portable domain logic and ESP32-specific adapters. Chip-family selection is explicit; board profiles own flash layout, crystal, pin routing and hardware revision facts.

## Host-side OTA tooling

The Go code retained under `tools/ota` is host tooling only. It builds signed Rust OTA v2 release envelopes and manages the signing key. It is not linked into device firmware. The protocol implementation under `ota/v2` is shared with Rust compatibility tests and must remain format-stable.

## Delivery

The Cloudflare Worker serves only the Rust OTA v2 asset namespace on this branch. It does not hold the signing key and is not an OTA trust authority. Keep it until the device has a fully validated direct HTTPS downloader.

## Branch safety

This cleanup is limited to `experiment/rust-esp32`. The legacy production/reference branches `main` and `dev` are intentionally preserved. Do not merge this development branch into either without an explicit migration/release decision.
