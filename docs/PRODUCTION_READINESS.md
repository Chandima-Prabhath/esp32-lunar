# Production readiness checklist

Rust is the sole firmware implementation, but this branch is still an engineering prototype and is not a client production release.

## OTA security and recovery

- [x] Define a nonce-bound Ed25519 time-response protocol and Worker endpoint. The Worker requires the out-of-band `TIME_SIGNING_KEY_PKCS8` secret; device-side network transport is still pending. Never trust HTTP Date, ordinary NTP, or an unauthenticated clock to establish certificate validity.
- [ ] Verify the exact account-specific Worker hostname's live chain against the initial GTS Root R4 anchor, and validate hostname, chain, validity dates, and TLS handshake signatures.
- [ ] Implement bounded DNS/TCP/TLS transport with strict HTTP framing, redirect policy, timeouts, retry/backoff, and connection-loss handling.
- [ ] Wire signed metadata and image downloading into the ESP32 flash transaction. The portable OTA transaction and partition flash adapter exist, but no network update task currently invokes them.
- [ ] Persist a monotonic firmware security version using a hardware-backed anti-rollback mechanism; a normal flash journal alone is not a secure anti-rollback boundary.
- [ ] Exercise interrupted downloads, power loss during erase/write, failed readback, bad signatures, incompatible devices, rollback, and first-boot health confirmation on real hardware.
- [ ] Establish signing-key custody, rotation/revocation, release approval, and a repeatable signed-release process.

## Device and manufacturing security

- [ ] Define Secure Boot v2, flash encryption, eFuse provisioning, recovery, and key custody for manufacturing.
- [ ] Verify configuration and credential writes use the correct encrypted-flash path when flash encryption is enabled. The prototype currently stores credentials in ordinary flash.
- [ ] Replace serial Wi-Fi provisioning with customer onboarding and safe credential replacement/reset behavior.
- [ ] Define LAN control access policy and protect customer settings against unauthorised changes.
- [ ] Implement the physical LED driver after the strip, driver IC, current limits, thermal limits, and electrical interface are finalized.
- [ ] Validate continuous 24/7 operation, thermal behavior, Wi-Fi reconnects, brownouts, and repeated power interruptions.

## Hardware qualification

- [ ] Confirm the production module/MCU variant, silicon revision, flash capacity, crystal, GPIO mapping, and partition map.
- [ ] Approve each physical board profile with manufacturing evidence. The ESP32-S3 target is compile/emulator portability validation only, not an approved physical profile.
- [ ] Validate factory flashing, bootloader recovery, OTA slot sizing, and rollback behavior on each approved board.

CI builds and emulates firmware. It does not validate physical hardware, flash devices, deploy OTA, or approve a client production release. Do not enable OTA in production builds until the security and recovery gates above are complete.
