# OTA protocol consolidation

## Canonical protocol

Rust OTA v3 is the only active OTA contract:

- `lunar_core::update::UpdateManifest` defines the canonical 152-byte manifest
  body.
- `SignedUpdateManifest` adds a 64-byte Ed25519 signature; `manifest.bin` is
  exactly 216 bytes.
- `lunar_core::ota` owns compatibility preflight and the flash transaction.
- `src/platform/ota_transport.rs` owns the fixed-origin Nanofish HTTP/TLS
  client and streams image chunks into the transaction.
- `src/platform/ota.rs` adapts ESP-IDF A/B partitions and exposes
  `check_and_install`.
- `tools/release` is the sole release package implementation.
- `relay/worker.js` serves GitHub Release assets through the fixed Worker host.

The duplicate Go OTA v2 descriptor, two-slot image hashes, Go packager, Go
public-key source and JSON board-profile mirror have been removed. The Worker
no longer exposes v2 endpoints. One signed manifest authorizes one raw ESP
application image; the device chooses its own inactive slot.

## Network-to-flash flow

1. Check Wi-Fi link and DHCP readiness; resolve only the fixed Worker hostname.
2. Fetch the manifest over TLS 1.3. Certificate verification is deliberately
   disabled; no credentials or customer data are sent.
3. Parse the manifest and verify its key identifier and Ed25519 signature.
4. Preflight product, board, MCU, silicon, hardware revision, flash capacity,
   layout, bootloader ABI, release channel and firmware/security version before
   requesting the image.
5. Fetch the exact signed image length. Nanofish handles HTTP framing; OTA
   policy rejects redirects, duplicate lengths, transfer/content encoding,
   content ranges, unexpected content types and incorrect lengths.
6. Validate the complete response head before `OtaTransaction::start` can
   erase the inactive slot.
7. Push body fragments through fixed buffers into the flash transaction.
   Verify exact length, source digest, flash readback and ESP image structure.
8. Leave ESP-IDF rollback armed until mandatory startup health milestones pass.

The network entry point is implemented but deliberately not scheduled. It
loads a CRC-checked two-slot version journal. The pending candidate is written
before boot selection changes and the confirmed floor is committed only after
bootloader confirmation and startup health. The journal survives ordinary
settings writes and power loss, but is not resistant to a full flash rewrite.
Production still requires a hardware-backed anti-rollback mechanism.

## Hosting and release status

The Worker serves:

- `/rust-v3/stable/latest/manifest.bin`
- `/rust-v3/stable/latest/firmware.bin`
- `/rust-v3/development/latest/manifest.bin`
- `/rust-v3/development/latest/firmware.bin`

Stable delivery is intentionally blocked. Development release assets are
published only by a manual workflow dispatch on `experimental`, with the
development-only signing seed supplied through the protected Actions secret.
The Worker source is updated but has not been deployed. No OTA release assets
have been published and no physical device has been flashed.

## Remaining work

- Persistent firmware/security version floor with power-loss-safe confirmation.
- Runtime chip/flash/partition identity discovery and compatibility checks.
- Controlled TLS interoperability test against a deployed Worker and real
  GitHub Release assets.
- Development signing-secret setup and a manually approved test release.
- Full fault injection at every erase/write/readback/activation boundary.
- Production trust-anchor separation, offline key custody and manufacturing
  recovery before any stable release.
