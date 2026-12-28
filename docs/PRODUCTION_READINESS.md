# Production readiness

This checklist tracks the current product release gate. Repository-wide rules and approval boundaries are defined in [POLICIES.md](../POLICIES.md).

The current branch is an engineering prototype, not a client production release.

## OTA and recovery

- [x] Canonical single-image OTA manifest with Ed25519 signature, compatibility fields, firmware/security versions and SHA-256 digest.
- [x] Rust-native host release package tool.
- [x] TLS 1.3 transport with certificate verification deliberately disabled, as explicitly selected by the project.
- [x] Bounded image streaming, digest verification, flash readback and ESP image validation before activation.
- [x] Rollback-enabled bootloader build and emulator tests for failed-candidate rollback and healthy-candidate confirmation.
- [x] Flash-backed two-slot version journal with pending-candidate reconciliation.
- [ ] Resolve and physically qualify the current GitHub HTTPS request failure (`TcpError(Other)`).
- [ ] Complete physical end-to-end OTA, power-loss and rollback testing.
- [ ] Qualify hardware-backed anti-rollback for production; the current journal is vulnerable to full-flash rewrite.
- [ ] Qualify runtime MCU/flash/partition identity and a real board-revision source.
- [ ] Establish production signing-key separation, custody, rotation and recovery.

## Device and manufacturing

- [ ] Protect Wi-Fi credentials at rest; the current settings journal is not encrypted.
- [x] Implement WPA2 setup-AP onboarding, captive DNS/HTTP portal, bounded station retries and verified credential replacement.
- [ ] Define a physical credential-erasure/factory-reset interaction and qualify recovery behavior on hardware.
- [ ] Authenticate and authorize local control; replace state-changing GET routes and add request limits.
- [ ] Select and implement the physical LED strip/driver electrical interface.
- [ ] Qualify continuous 24/7 operation, thermal behavior, Wi-Fi power policy, reconnects and brownouts.
- [ ] Define manufacturing provisioning, board identity, factory tests and safe recovery for every approved hardware profile.
- [ ] Confirm production MCU/module, silicon revision, flash capacity, crystal, GPIO mapping and partition map.

## Release controls

- [x] Keep development OTA publication separate from ordinary CI.
- [x] Keep physical eFuse programming disabled by default.
- [ ] Complete all production gates and obtain explicit owner approval before promoting to `main` or publishing stable firmware.

CI and emulator success are necessary but insufficient for physical qualification. Never flash hardware, deploy services, program eFuses or publish production firmware without explicit approval.
