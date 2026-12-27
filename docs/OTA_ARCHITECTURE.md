# Rust-native OTA architecture

**Status:** Architecture decision for the replacement OTA subsystem  
**Supersedes:** provisional Rust OTA v2 / Go release tooling / Cloudflare Worker  
**Scope:** ESP32 Rust firmware, release tooling, update hosting and recovery

## 1. Decision

Build OTA as a Rust-first subsystem designed around the actual Moon Lamp
firmware and ESP-IDF A/B boot process. The current v2 protocol, Go packager and
Cloudflare Worker are disposable prototypes. They are not compatibility
requirements and will be retired after the replacement is validated.

Firmware authenticity comes from an Ed25519 signature over canonical release
metadata and a SHA-256 digest of the image. The network is an untrusted byte
delivery mechanism. **The device will not require public CA certificates,
certificate expiry checks or trusted wall-clock time to authenticate firmware.**

Use plain HTTP for the device-to-update-host transfer. Do not send credentials,
tokens, customer information or private data over that connection. HTTP does
not provide confidentiality or availability; signed metadata and image hashing
provide authenticity/integrity. An attacker may block, delay, replay or corrupt
traffic, and the device must fail safely.

No Cloudflare Worker, TLS bootstrap, certificate store or general-purpose TLS
stack is part of the target firmware architecture.

## 2. Constraints and non-goals

- Current prototype: classic ESP32, 4 MiB flash, ESP-IDF rollback-enabled
  bootloader and two OTA application slots.
- Firmware is `no_std`; network and flash work must use bounded buffers and
  bounded state.
- Image transfer must not allocate a buffer proportional to image size.
- No network request may contain Wi-Fi credentials or customer secrets.
- The device does not need a trusted clock for signature verification.
- The first replacement targets the current classic ESP32 board profile.
  Other chips/boards require explicit profiles and qualification.
- This subsystem is not a remote shell, telemetry service or customer-data
  transport.
- Physical eFuse programming remains prohibited by the existing safety policy.

## 3. Release format

Use one canonical signed manifest for one application image. Do not encode
separate image hashes for OTA slot A and B: ESP-IDF application images are
position-independent between the two slots, and the device chooses its own
inactive slot.

The manifest must bind at least:

- Format magic and protocol version.
- Product ID and exact board/profile ID.
- MCU family, variant and supported silicon revision range.
- Hardware revision range.
- Minimum flash capacity and partition-layout identifier.
- Required bootloader ABI/capabilities.
- Release channel and monotonically increasing firmware version.
- Image byte length and SHA-256 digest.
- A domain-separated signature over the exact canonical manifest bytes.

Parsing is strict: exact length, canonical field encoding, supported enum
values, valid identifier encoding, reserved bytes zero, bounded image size,
and no trailing data. Unknown format versions and unknown hardware identities
fail closed.

The host release tool and device parser must share one Rust protocol
implementation. The public verification key must have one canonical source;
CI must prove the key embedded in firmware matches the key used by the release
tool. Private signing material must never be stored in the firmware repository
or CI.

The output package is intentionally small and unambiguous:

- `manifest.bin` — signed metadata.
- `firmware.bin` — one standard ESP-IDF application image.
- `SHA256SUMS` — operator/package integrity manifest.
- `release-info.txt` — human-readable build identity and source commit.

No duplicate `app-a.bin` / `app-b.bin` payloads and no separate unsigned
signature download.

## 4. Transport

The first implementation uses Embassy DNS/TCP and a deliberately small HTTP/1.1
client over plain HTTP.

- The endpoint is a public static object path selected by the board/release
  configuration; hosting must permit direct HTTP without redirecting to HTTPS.
- No redirects. A redirect is a configuration error, not an invitation to
  follow an arbitrary URL.
- Require a valid HTTP status and exactly one valid `Content-Length`.
- Reject chunked transfer encoding, content encoding/compression, duplicate
  framing headers, malformed headers, premature EOF and trailing image bytes.
- Bound DNS, connect, header, body-idle and whole-update durations.
- Use fixed-size buffers, a single bounded connection at a time and explicit
  retry/backoff. Never hold a flash lock while waiting for network data.
- Close the connection on every error path.
- The server may be compromised or the network may be hostile. Do not trust
  DNS, HTTP headers, response status or transport-provided time as security
  evidence.

GitHub Releases are not the device transport origin because GitHub enforces
HTTPS and redirect behavior. The host can still store or publish release
artifacts elsewhere, but the device endpoint must be a stable plain-HTTP static
origin. Selecting and operating that origin is a deployment decision, not a
firmware trust decision.

## 5. Update transaction

The update state machine must make the order of operations explicit:

1. Check update policy/channel and acquire the update lock.
2. Resolve the configured host and fetch only the fixed-size manifest.
3. Parse and verify the Ed25519 signature before requesting image bytes.
4. Compare product, board, MCU, silicon revision, hardware revision, flash
   capacity, layout and bootloader requirements with the device's validated
   identity.
5. Reject versions at or below the trusted anti-rollback floor. Verify the
   image fits the selected inactive slot. Do all preflight checks before erase.
6. Discover the active and inactive slots from the actual validated partition
   table. Never infer the active slot from a release URL or a build-time guess.
7. Erase only the inactive slot, in bounded sector-aligned operations.
8. Stream exactly the signed image length into flash using fixed-size staging
   buffers. Hash received bytes while writing; handle short reads correctly.
9. Reject early EOF, extra bytes, malformed HTTP framing, network timeout,
   flash errors and digest mismatch. The current boot selection must remain
   unchanged on every failure.
10. Read back the programmed image, verify the digest and validate the ESP
    image structure/chip/revision before changing boot selection.
11. Ask the ESP-IDF OTA bootloader to activate the candidate with rollback
    enabled. Never mark it valid in the downloader.
12. On the next boot, run explicit firmware health checks. Confirm only after
    mandatory local services are operational. Otherwise leave rollback armed.

The transaction must be restart-safe. Power loss during erase/write must leave
the previous active image bootable. A failed download may damage only the
inactive slot. Boot selection changes only after all authenticity, compatibility
and readback checks pass.

## 6. Anti-rollback

A signed version field prevents an attacker from inventing a new version, but
does not by itself stop replay of an older valid signed release.

Implement and test the version-floor state machine independently of hardware.
A normal flash journal is useful for detecting accidental downgrade and
remembering update state, but is not resistant to an attacker who can rewrite
flash. Production-grade resistance to physical rollback requires a qualified
hardware-backed monotonic enforcement mechanism and a Secure Boot policy.

The current eFuse interlock remains closed. Do not add or invoke physical
eFuse-writing code as part of the OTA implementation. Emulator tests must
remain software-only. Any future physical provisioning requires the separate
approval defined in `POLICIES.md`.

## 7. Update scheduling and resource policy

- Do not keep a separate radio connection alive just for OTA; reuse the
  product's existing station connection.
- Do not poll continuously. Check at boot after the device is operational and
  then on a conservative interval with exponential backoff and jitter.
- Never interrupt provisioning, credential changes or active user control.
- Avoid repeated flash writes when the installed version is already current.
- Keep OTA buffers statically bounded and measure peak heap/stack use in CI
  and emulator/hardware qualification.
- Make update status observable without exposing secrets or flooding serial
  logs.

## 8. Test strategy

Host tests must cover manifest canonicalization, malformed lengths, reserved
bytes, invalid identifiers, unsupported identities, signatures, key mismatch,
version policy and digest handling. Fuzz the parser and HTTP response parser.

A fault-injecting flash/boot model must simulate failure or power loss at every
erase, write, readback, validation and activation boundary. Test short network
reads, early EOF, extra bytes, disconnects, timeout, duplicate/conflicting
headers, redirects, oversized lengths, wrong digest, wrong board, old version,
and a corrupt inactive slot.

Emulator integration must boot the old image, install a signed candidate using
the same transaction state machine, activate it, test first-boot confirmation
and rollback, and prove the old image remains selected after every injected
failure. These tests are software evidence only.

Physical testing is a separate approval-gated qualification activity. Never
flash user hardware, deploy an update endpoint or program eFuses as part of
ordinary CI.

## 9. Retirement plan for provisional OTA v2

1. [x] Implement the new shared Rust manifest/parser and host release CLI.
2. Implement the plain-HTTP client and signed update transaction.
3. Add end-to-end host/fault-injection/emulator tests and validate the release
   package independently.
4. Add a static HTTP test origin and exercise the real network framing path.
5. Only then remove `ota/v2`, `tools/ota`, the old Go public-key source,
   `relay/` and v2-specific CI jobs.
6. Remove stale v2 docs, routes and artifacts after confirming no supported
   device or release process depends on them.

The old protocol is not to be extended while this replacement is in progress.


## 10. Transport decision: HTTP, not certificate-bypass HTTPS

The device uses direct HTTP for the public OTA objects. Do not add a TLS stack
whose only policy is to accept every server certificate. Such a connection
encrypts traffic but does not authenticate the server; an active intermediary
can still terminate TLS and replace the response. The Ed25519 release signature
already supplies the authenticity needed to prevent unauthorized firmware,
while HTTP avoids TLS handshake state, record buffers, cryptographic code and
additional heap pressure on the 4 MiB classic ESP32 prototype.

This is an explicit resource and threat-model decision, not an accidental
fallback. No credentials, customer data, tokens or private information may be
sent over OTA transport. The device must authenticate the signed manifest
before requesting the image, verify the exact image digest while streaming,
read it back, validate the ESP image and only then activate it.

The transport must not silently downgrade from HTTPS to HTTP or follow
redirects. The configured origin is fixed by the release channel/board profile;
an endpoint that redirects or requires HTTPS is misconfigured and the update
fails closed. If a future product requirement needs transport confidentiality,
revisit TLS as a separate measured design decision. Firmware authenticity must
remain independent of TLS certificate validation.
