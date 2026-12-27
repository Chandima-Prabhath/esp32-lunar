# Production readiness checklist

Project-wide rules and approval boundaries are defined in [POLICIES.md](../POLICIES.md). This checklist tracks implementation status and does not override those policies.

Rust is the sole firmware implementation, but this branch is still an engineering prototype and is not a client production release.

## OTA security and recovery

- [x] Establish release authenticity using the Ed25519-signed OTA v2 descriptor. Public CA certificates and network time are not part of the firmware trust model.
- [ ] Implement bounded DNS/TCP/HTTP transport with strict response framing, fixed timeouts, retry/backoff, connection-loss handling, and no credentials in OTA requests.
- [ ] Wire signed metadata preflight and streaming image download into the ESP32 flash transaction. Reject incompatible hardware and non-increasing versions before erasing the inactive slot.
- [ ] Validate the no-factory two-slot candidate partition table and initial OTA-slot boot selection on emulator and hardware.
- [x] Add a fail-closed eFuse provisioning policy: physical burns disabled by default, separate opt-in feature, explicit acknowledgement gate, and no CI opt-in.
- [x] Add a software-only monotonic eFuse secure-version model and run it in the ESP32 emulator; this validates policy logic, not hardware/bootloader eFuse enforcement.
- [ ] Implement and test hardware-backed anti-rollback using the supported ESP32 eFuse secure-version mechanism; a normal flash journal alone is not a secure anti-rollback boundary.
- [ ] Define an eFuse security-version budget and production provisioning procedure. Never burn irreversible eFuse fields during ordinary development or CI.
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


Physical eFuse programming is intentionally unavailable by default. The checked-in `firmware/rust/security/efuse-policy.toml` keeps it disabled. Enabling it later requires an explicit policy edit, a dedicated Cargo feature, and an exact acknowledgement supplied only by an intentionally approved build. CI must never set that acknowledgement. The emulator model is software-only and cannot burn or persist physical eFuse state.
