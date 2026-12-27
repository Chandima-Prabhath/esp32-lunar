# Rust-native OTA architecture

**Status:** Signed Rust OTA v3 transaction and plain-HTTP device transport are implemented; hosting compatibility, exhaustive fault injection, scheduling and production anti-rollback remain open.  
**Supersedes:** provisional Rust OTA v2, Go release tooling and old Worker routes.  
**Scope:** ESP32 Rust firmware, release tooling, update hosting and recovery.

## 1. Decision and threat model

Firmware authenticity is established by an Ed25519 signature over canonical release metadata and a SHA-256 digest of the image. The network is an untrusted byte-delivery mechanism. The firmware uses plain HTTP over TCP port 80 and does not contain a TLS implementation, certificate store, certificate clock, or certificate-verification bypass.

The OTA origin carries public signed metadata and firmware bytes only. It must never receive Wi-Fi credentials, customer data, bearer tokens, signing secrets, or other private information. A network attacker can observe, block, delay, replay, or corrupt traffic. The device rejects modified or incompatible images through signature, identity, version, exact-length, digest, readback and ESP-image validation. Persistent anti-rollback state is required to reject replay of older valid releases.

This deliberately separates firmware authenticity from transport security. HTTP is not trusted; the signed manifest is. No silent HTTPS fallback or redirect following is permitted. If the free hosting origin cannot serve the fixed objects over unredirected HTTP, the transport must fail closed and the hosting design must change rather than quietly reintroducing TLS.

The Worker is a delivery adapter, not a signing authority.

## 2. Constraints

- Current prototype: classic ESP32, 4 MiB flash, ESP-IDF rollback-enabled bootloader and two OTA application slots.
- Firmware is `no_std`; network and flash work use bounded buffers and state.
- Image transfer never allocates a buffer proportional to image size.
- No network request contains Wi-Fi credentials or customer secrets.
- Physical eFuse programming remains prohibited by policy.
- Other chips/boards require explicit profiles and qualification.

## 3. Release format

Use one canonical signed manifest for one application image. The downloaded `manifest.bin` is 216 bytes: a 152-byte manifest body plus a 64-byte Ed25519 signature. The manifest binds product, board/profile, MCU family/variant, silicon/hardware revision ranges, flash capacity, partition layout, bootloader ABI, channel, firmware/security versions, image length and SHA-256 digest.

Parsing is strict: exact length, canonical fields, supported enum values, valid identifiers, reserved bytes zero, bounded image size and no trailing data. Unknown formats and hardware identities fail closed.

The package contains `manifest.bin`, `firmware.bin`, `SHA256SUMS` and `release-info.txt`. The device selects its own inactive slot; the release does not contain duplicate A/B images.

The Rust release tool checks the development signing seed against the embedded development trust anchor. The seed may be supplied only through the protected `LUNAR_OTA_DEVELOPMENT_SIGNING_KEY_HEX` Actions secret for a manual development release. Production signing material must be separate, offline-controlled and unavailable to ordinary CI. Stable packaging is disabled until production key separation and qualification exist.

## 4. Transport

The device transport uses Nanofish's transport-generic no_std HTTP client over the existing Embassy DNS/TCP stack. Nanofish is built without its optional TLS or Embassy integration features; the firmware owns DNS resolution, socket buffers, connection timeout and fixed-origin policy. The client uses bounded request/response buffers and streams image fragments directly to the OTA transaction.

- Fixed Worker hostname and channel-specific static object paths.
- TCP port 80 only; no HTTPS or TLS dependency in the firmware.
- No device-facing redirects; any 3xx response is rejected.
- Exactly one valid `Content-Length`, expected content type and exact object size are required.
- Reject duplicate framing headers, transfer/content encoding, content ranges, trailers, malformed responses, premature EOF and incorrect lengths.
- The Worker may follow its upstream GitHub Release asset redirect server-side; the device never follows redirects.
- The Worker serves public GitHub Release assets; no credentials are sent.
- GitHub Releases and the existing Worker remain the no-paid-hosting candidate, subject to free-tier quotas and a real HTTP compatibility test.

## 5. Update transaction

1. Confirm Wi-Fi link and DHCP configuration; resolve only the fixed host.
2. Fetch the fixed-size manifest over plain HTTP.
3. Parse it and verify the Ed25519 key identifier and signature.
4. Check product, board, MCU, silicon/hardware revision, flash capacity, layout, bootloader ABI, channel and firmware/security version.
5. Reject versions at or below the trusted persistent floor and verify the image fits the inactive slot before erase.
6. Discover active/inactive slots from the validated partition table.
7. Validate the complete image response head before starting the transaction.
8. Stream exact image length through fixed buffers into the inactive slot.
9. Verify received digest, flash readback and ESP image structure.
10. Activate only after all checks; keep bootloader rollback armed.
11. Confirm only after mandatory startup health milestones pass.

The transaction leaves the active image selected on every download, framing, flash, digest or validation failure. A partial write may damage only the inactive slot.

The `check_and_install` entry point is implemented but not scheduled. It loads a CRC-checked two-slot journal stored in reserved sectors of the configuration partition. The pending version/security floor, target slot and image digest are persisted before boot selection changes. After startup health passes, the bootloader state is marked valid and the confirmed floor is committed. If power is lost between those operations, the next boot reconciles the pending record. Ordinary settings writes do not erase the OTA journal.

This is software rollback protection against network replay, not physical tamper resistance. A full flash rewrite can erase it; production still needs a qualified hardware-backed monotonic mechanism. OTA scheduling remains disabled pending hosting verification, exhaustive failure injection and authorized hardware qualification.

## 6. Anti-rollback

A signed version prevents an attacker from inventing a new version, but does not by itself stop replay of an older valid release. The two-slot OTA journal records the pending candidate before activation and advances the confirmed firmware/security floor only after health confirmation. Power loss before activation, during first boot or between bootloader confirmation and journal commit is reconciled without advancing the floor prematurely.

The journal detects network replay and accidental downgrade but is not resistant to an attacker who can rewrite flash. Production-grade physical rollback resistance requires a qualified hardware-backed monotonic mechanism and Secure Boot policy.

The eFuse interlock remains closed. Do not add or invoke physical eFuse-writing code as part of OTA without separate explicit approval.

## 7. Resource and scheduling policy

Reuse the product's existing Wi-Fi station connection; do not keep a separate radio alive for OTA. Do not poll continuously. Any future scheduler must run only after startup health and use a conservative interval with backoff. Never interrupt provisioning or active user control. Measure peak static RAM, stack high-water marks and concurrent local-control usage before production. TLS record buffers are bounded at compile time and must be included in peak-RAM and stack measurements.

## Serial diagnostics

Firmware diagnostics use the allocation-free structured logger in
`src/platform/logging.rs`. Records include boot-relative milliseconds,
severity, module and a deterministic 32-bit event ID derived from the static
format string. Event IDs remain stable while the message format remains
unchanged. The default build includes ERROR/WARN/INFO; DEBUG and TRACE can be
enabled through the `log-debug` and `log-trace` Cargo features. Formatting
uses `core::fmt::Arguments` and writes directly to UART without allocating.
The panic handler retains a minimal direct UART fallback so it can report
failures even if the normal runtime clock is unavailable.

## 8. Tests and release status

CI tests portable manifest/release logic, classic ESP32 build, rollback-enabled bootloader and emulator flash/rollback/confirmation. Remaining tests include transport framing/fuzzing, full flash transaction fault injection, live HTTP-origin verification and physical-device qualification after explicit approval.

The legacy Worker source is not deployed or used by the device. Development release assets may exist on GitHub Releases; development publishing is a manual workflow dispatch on `experimental`. Stable publishing remains disabled.

## 9. Retirement status for OTA v2

- [x] Rust single-image manifest and host release CLI.
- [x] Rust signed streaming transaction and version journal.
- [x] Fixed-origin plain-HTTP device transport without TLS features.
- [x] Worker v3 routes and release asset contract.
- [x] Manual development release workflow with explicit signing-secret gate.
- [x] Remove Go v2 packages, Go module, duplicate public-key source and JSON board-profile mirror.
- [x] Remove old v2 Worker routes and legacy Go CI jobs.
- [ ] Live-test plain HTTP against a real signed GitHub Release asset.
- [ ] Complete fault injection and physical device qualification before scheduling OTA.
