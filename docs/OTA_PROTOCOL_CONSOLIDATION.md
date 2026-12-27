# OTA protocol consolidation

## Canonical protocol

The Rust signed single-image OTA transaction is the only active OTA contract. Its binary manifest schema is v2:

- `lunar_core::update::UpdateManifest` defines the canonical 152-byte manifest body.
- `SignedUpdateManifest` adds a 64-byte Ed25519 signature; `manifest.bin` is exactly 216 bytes.
- `lunar_core::ota` owns compatibility preflight and the flash transaction.
- `src/platform/ota_transport.rs` owns the fixed-origin GitHub Releases HTTPS client over Embassy TCP/DNS and streams image chunks into the transaction. Its TLS client is currently unverified.
- `src/platform/ota.rs` adapts ESP-IDF A/B partitions and exposes `check_and_install`.
- `tools/release` is the sole release package implementation.
- `relay/worker.js` is legacy delivery code and is not used by the current firmware transport.

The firmware uses Nanofish TLS over port 443, but currently constructs `SmallHttpTlsClient::unverified`. TLS encrypts traffic but does not authenticate the server certificate or hostname. The client permits only the configured GitHub origin and explicitly allowlisted HTTPS release-asset hosts. Public release bytes are not confidential; no Wi-Fi credentials, customer data, bearer tokens, or signing secrets are sent over OTA. Certificate verification with a trusted clock remains a production requirement.

Firmware authenticity comes from the Ed25519 signature over the canonical manifest. Manifest schema v2 stores versioned 128-bit binary product, board and layout identifiers derived from full profile names using domain-separated SHA-256. It also binds MCU identity, silicon and hardware revision ranges, bootloader ABI, channel, firmware/security versions, exact image size, and SHA-256 digest. This trust decision is independent of DNS, TCP, HTTP, and hosting-provider identity. A network attacker can deny service or replay old objects, but cannot produce an accepted modified image without the release signing key; the device's compatibility/version preflight rejects unauthorized targets and downgrades.

## Network-to-flash flow

1. Check Wi-Fi link and DHCP readiness; resolve only the fixed GitHub Releases hostname.
2. Fetch the 216-byte signed manifest over HTTPS from the fixed GitHub Releases origin.
3. Require a successful response with one exact Content-Length and the expected binary content type; permit only the single redirect to an explicitly allowlisted HTTPS GitHub asset host, and reject other redirects, duplicate or malformed framing, transfer/content encoding, ranges, trailers, and unexpected response metadata.
4. Parse the manifest and verify its key identifier and Ed25519 signature.
5. Preflight product, board, MCU, silicon, hardware revision, flash capacity, layout, bootloader ABI, release channel and firmware/security version before requesting the image.
6. Fetch the exact signed image length. The HTTP client streams body fragments through a bounded buffer; the OTA sink validates the response head before `OtaTransaction::start` can erase the inactive slot.
7. Push body fragments into the flash transaction. Verify exact length, source digest, flash readback and ESP image structure.
8. Persist the pending candidate journal before boot selection changes, then software-reset into the selected candidate. Leave ESP-IDF rollback armed until mandatory startup health milestones pass; commit the confirmed software version floor only after bootloader confirmation and startup health.

The network entry point is implemented but deliberately not scheduled. The two-slot version journal survives ordinary settings writes and power loss, but is not resistant to a full flash rewrite. Production still requires a hardware-backed anti-rollback mechanism.

## Hosting and release status

The current firmware requests public GitHub Release assets directly:

- `https://github.com/Chandima-Prabhath/esp32-lunar/releases/download/dev-latest/manifest.bin`
- `https://github.com/Chandima-Prabhath/esp32-lunar/releases/download/dev-latest/firmware.bin`
- Stable assets use the `stable-latest` tag, but stable publishing is disabled.

Development release assets are published only by a manual workflow dispatch on `experimental`, with the development-only signing seed supplied through the protected Actions secret. The legacy Worker is not part of this device path. No physical device has been flashed as part of this work.

## Remaining qualification

- Implement TLS certificate and hostname verification with a trusted-time strategy; the current unverified TLS mode is development-only.
- Replace the unauthenticated TCP port 80 control API's state-changing GET routes with authenticated requests and per-device credential provisioning/rotation.
- Measure always-on Wi-Fi current and temperature on the actual board. The pinned esp-radio default is `PowerSaveMode::None`; available modem-sleep modes use an unstable API and change receive latency.
- Add end-to-end transport/flash fault injection, including malformed responses, truncation, connection loss, wrong signatures, incompatible hardware, digest/readback failures, and power loss at every journal/activation boundary.
- Qualify physical chip/flash identity and the partition/bootloader combination on the prototype before any field test.
- Establish offline signing-key custody, recovery and hardware-backed anti-rollback before stable releases.
- Keep OTA scheduling disabled until the complete path has passed emulator tests and separately authorized hardware qualification.
