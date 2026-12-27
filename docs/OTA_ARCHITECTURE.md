# Rust-native OTA architecture

**Status:** Rust OTA v3 transport and release path implemented; scheduling,
deployment and persistent anti-rollback remain open.  
**Supersedes:** provisional Rust OTA v2, Go release tooling and old Worker routes.  
**Scope:** ESP32 Rust firmware, release tooling, update hosting and recovery.

## 1. Decision and threat model

Firmware authenticity comes from an Ed25519 signature over canonical release
metadata and a SHA-256 digest of the image. The network is an untrusted byte
delivery mechanism. The device deliberately does not validate server
certificates, certificate chains, hostnames, expiry dates or trusted wall-clock
time. TLS is encrypted transport only; an active intermediary can terminate
the connection and replace bytes. Only the signed manifest authorizes firmware.

Use TLS 1.3 with certificate verification disabled for device-to-Worker
transport. Do not send credentials, tokens, customer information or private
data over that connection. A network attacker can block, delay, replay or
corrupt traffic; signed metadata and image hashing prevent an unauthorized
image from being installed. A persistent firmware/security-version floor is
required to reject replay of old signed releases.

The platform uses Nanofish's no_std HTTP/TLS client over Embassy DNS/TCP. SNI is
sent only for edge routing, not identity. The TLS peer is intentionally
unverified; no CA store, certificate-expiry logic or trusted clock is needed.
The Worker is a delivery adapter, not a signing authority.

## 2. Constraints

- Current prototype: classic ESP32, 4 MiB flash, ESP-IDF rollback-enabled
  bootloader and two OTA application slots.
- Firmware is `no_std`; network and flash work use bounded buffers and state.
- Image transfer never allocates a buffer proportional to image size.
- No network request contains Wi-Fi credentials or customer secrets.
- Physical eFuse programming remains prohibited by policy.
- Other chips/boards require explicit profiles and qualification.

## 3. Release format

Use one canonical signed manifest for one application image. The downloaded
`manifest.bin` is 216 bytes: a 152-byte manifest body plus a 64-byte Ed25519
signature. The manifest binds product, board/profile, MCU family/variant,
silicon/hardware revision ranges, flash capacity, partition layout, bootloader
ABI, channel, firmware/security versions, image length and SHA-256 digest.

Parsing is strict: exact length, canonical fields, supported enum values,
valid identifiers, reserved bytes zero, bounded image size and no trailing
data. Unknown formats and hardware identities fail closed.

The package contains `manifest.bin`, `firmware.bin`, `SHA256SUMS` and
`release-info.txt`. The device selects its own inactive slot; the release
does not contain duplicate A/B images.

The Rust release tool checks the development signing seed against the embedded
development trust anchor. The seed may be supplied only through the protected
`LUNAR_OTA_DEVELOPMENT_SIGNING_KEY_HEX` Actions secret for a manual
development release. Production signing material must be separate,
offline-controlled and unavailable to ordinary CI. Stable packaging is
disabled until production key separation and qualification exist.

## 4. Transport

The implemented client uses Embassy DNS/TCP and Nanofish's no_std HTTP/TLS
client. It uses TLS 1.3 with certificate verification disabled and fixed
request/record buffers.

- Fixed Cloudflare Worker hostname and channel-specific static object paths.
- SNI for routing only; no certificate, hostname or expiry verification.
- No device-facing redirects. The Worker follows GitHub's upstream release
  asset redirect and returns a direct response.
- Exactly one valid `Content-Length`, expected content type and exact object
  size are required.
- Reject redirects, duplicate framing headers, transfer/content encoding,
  content ranges, malformed responses, premature EOF and trailing data.
- The Worker serves public GitHub Release assets; no credentials are sent.
- GitHub Releases and the existing Worker are the no-paid-hosting path,
  subject to their free-tier quotas.

## 5. Update transaction

1. Confirm Wi-Fi link and DHCP configuration; resolve only the fixed host.
2. Fetch the fixed-size manifest over unverified TLS.
3. Parse it and verify the Ed25519 key identifier and signature.
4. Check product, board, MCU, silicon/hardware revision, flash capacity,
   layout, bootloader ABI, channel and firmware/security version.
5. Reject versions at or below the trusted persistent floor and verify the
   image fits the inactive slot before erase.
6. Discover active/inactive slots from the validated partition table.
7. Validate the complete image response head before starting the transaction.
8. Stream exact image length through fixed buffers into the inactive slot.
9. Verify received digest, flash readback and ESP image structure.
10. Activate only after all checks; keep bootloader rollback armed.
11. Confirm only after mandatory startup health milestones pass.

The transaction leaves the active image selected on every download, framing,
flash, digest or validation failure. A partial write may damage only the
inactive slot.

The `check_and_install` entry point is implemented but not scheduled. It
loads a CRC-checked two-slot journal stored in reserved sectors of the
configuration partition. The pending version/security floor, target slot and
image digest are persisted before boot selection changes. After startup health
passes, the bootloader state is marked valid and the confirmed floor is
committed. If power is lost between those operations, the next boot reconciles
the pending record. Ordinary settings writes do not erase the OTA journal.

This is software rollback protection against network replay, not physical
tamper resistance. A full flash rewrite can erase it; production still needs a
qualified hardware-backed monotonic mechanism. OTA scheduling remains disabled
until runtime identity and live end-to-end recovery tests are complete.

## 6. Anti-rollback

A signed version prevents an attacker from inventing a new version, but does
not by itself stop replay of an older valid release. The two-slot OTA journal
now records the pending candidate before activation and advances the confirmed
firmware/security floor only after health confirmation. Power loss before
activation, during first boot or between bootloader confirmation and journal
commit is reconciled without advancing the floor prematurely.

The journal detects network replay and accidental downgrade but is not
resistant to an attacker who can rewrite flash. Production-grade physical
rollback resistance requires a qualified hardware-backed monotonic mechanism
and Secure Boot policy.

The eFuse interlock remains closed. Do not add or invoke physical eFuse-writing
code as part of OTA without separate explicit approval.

## 7. Resource and scheduling policy

Reuse the product's existing Wi-Fi station connection; do not keep a separate
radio alive for OTA. Do not poll continuously. Check only after startup health
and on a conservative interval with backoff. Never interrupt provisioning or
active user control. Measure peak static RAM, stack high-water marks, TLS
buffers and concurrent local-control usage before production.

## 8. Tests and release status

CI tests portable manifest/release logic, Worker v3 routes, classic ESP32
build, rollback-enabled bootloader and emulator rollback/confirmation. Remaining
tests include HTTP/TLS fuzzing, a controlled TLS server, full fault injection
and physical-device qualification after explicit approval.

The Worker source is updated but not deployed. No OTA release assets have been
published. Development publishing is a manual workflow dispatch on
`experimental`; stable publishing remains disabled.

## 9. Retirement status for OTA v2

- [x] Rust single-image manifest and host release CLI.
- [x] Nanofish unverified-TLS client and signed streaming transaction.
- [x] Worker v3 routes and release asset contract.
- [x] Manual development release workflow with explicit signing-secret gate.
- [x] Remove Go v2 packages, Go module, duplicate public-key source and JSON
  board-profile mirror.
- [x] Remove old v2 Worker routes and legacy Go CI jobs.
- [ ] Live-test the Worker against a real signed GitHub Release asset.
- [ ] Add persistent anti-rollback/version state before scheduling OTA.
- [ ] Complete controlled device integration testing after explicit approval.
