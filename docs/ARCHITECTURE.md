# Repository architecture

## Device firmware

Rust is the only active device-firmware language. The Cargo workspace under `firmware/rust` contains portable domain logic and ESP32-specific adapters. Chip-family selection is explicit. The canonical TOML board profile generates firmware identity/configuration constants, and the build script validates its partition CSV geometry, including separate legacy-migration and NVS regions. Runtime silicon/flash detection is still a production requirement.

## OTA status

The existing OTA v2 protocol, Go release tool and Cloudflare Worker are
provisional engineering artifacts, not a production architecture commitment.
The active firmware does not invoke the OTA installer from its network path;
the Rust flash adapter is not an end-to-end OTA client. The replacement is specified in [OTA_ARCHITECTURE.md](OTA_ARCHITECTURE.md) and will be implemented around Rust firmware resource, partition, recovery and manufacturing constraints. Compatibility with provisional v2 is not required.

Do not delete current release/relay components until a replacement can
generate, deliver, verify, install and recover a signed update in tests. Retire
them deliberately after that gate is met.

## Branch safety

This cleanup is limited to `experiment/rust-esp32`. The historical `main` and `dev` branches are intentionally preserved. Do not merge this development branch into either without an explicit migration/release decision.
