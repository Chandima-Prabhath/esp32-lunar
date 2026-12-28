# CI and build validation

## Workflow scope

The Rust firmware workflow runs for pushes to `experimental` and pull requests targeting `dev`. Its jobs include:

- portable Rust domain, manifest and release-tool tests;
- classic ESP32 release build and eFuse fail-closed checks;
- rollback-enabled ESP-IDF bootloader build;
- ESP32 emulator tests for flash adapters, settings persistence, OTA rollback, candidate confirmation and version-floor handling;
- Nanofish TLS/HTTP host integration tests;
- ESP32-S3 compile/emulator portability checks.

The legacy Worker tests may still run as regression coverage for `relay/`; they do not mean the Worker is in the current device OTA path.

## What CI does not prove

Host tests isolate HTTP/TLS behavior from the radio. Emulator tests validate software integration and simulated flash behavior. Neither qualifies physical Wi-Fi, RF performance, GitHub transfer behavior on the ESP32, flash electrical characteristics, power/thermal behavior or manufacturing identity.

The ESP32 emulator currently stalls in `WifiController::new()` before station association and DHCP. It is not an end-to-end Wi-Fi test.

## Reproducibility and artifacts

`firmware/rust/Cargo.lock` is committed and builds use locked dependencies. Dependency updates are deliberate.

A successful push to `experimental` publishes a development USB-flashing package to `rust-esp32-artifacts`. This is a validated build artifact, not a signed OTA release and not a production release.

Signed development OTA publication is a separate manual workflow dispatch on `experimental`, requiring explicit inputs and the development signing secret. Ordinary pushes and pull requests do not publish OTA assets.

CI does not flash physical hardware, deploy the legacy Worker, program physical eFuses or promote a production release.
