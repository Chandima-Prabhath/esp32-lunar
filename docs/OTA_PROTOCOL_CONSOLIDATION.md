# OTA protocol consolidation

The active firmware now has exactly one OTA release contract:

- `lunar_core::update::UpdateManifest` is the canonical signed metadata.
- `lunar_core::update::SignedUpdateManifest` is the only signed envelope.
- `lunar_core::update::http` owns strict HTTP response framing.
- `lunar_core::ota` owns the transport-independent flash transaction.
- `src/platform/ota.rs` adapts the ESP-IDF A/B partitions to that transaction.
- `tools/release` is the only release package implementation.

The previous `LUNAROTA` v2 descriptor, its two-slot image hashes, duplicate HTTP
parser (including redirect and HTTP-Date policy), and duplicate protocol
signature adapter have been removed from the active Rust firmware. The new
manifest authenticates one application image. The device chooses its inactive
slot from the bootloader's actual partition state.

The transaction rejects an invalid signature, product/board/layout mismatch,
MCU or silicon mismatch, unsupported hardware revision, insufficient flash,
bootloader ABI mismatch, wrong release channel, non-increasing firmware
version, security-version downgrade, oversize image, early EOF, trailing data,
digest mismatch, flash readback mismatch, and invalid ESP image before changing
boot selection.

The anti-rollback security-version field is a policy input, not yet a
hardware-backed guarantee. The current software floor is not resistant to an
attacker who can rewrite ordinary flash. Physical eFuse provisioning remains
disabled and approval-gated.

This consolidation does not yet connect the transaction to a live network
source. DNS/TCP/TLS-or-HTTP transport, endpoint hosting, update scheduling,
runtime chip/flash identity discovery, and end-to-end fault injection remain
open work. No device has been flashed or any endpoint deployed.

## Transport and streaming follow-up

The Rust platform now has a bounded TLS 1.3 client for the existing Cloudflare
Worker hostname. It deliberately disables server-certificate verification;
TLS is opportunistic transport encryption, while Ed25519 signature verification
is the only release-authenticity check. No credentials or customer data are
sent. The HTTP layer rejects redirects, transfer/content encoding and
incorrect object lengths.

The portable installer is push-based. The transport validates the complete
response head before calling `OtaTransaction::start`, then pushes arbitrary
body fragments into fixed 1 KiB aligned flash writes. It verifies the signed
length, source digest, flash readback and ESP image before activation.

The Worker source serves `/rust-v3/{stable|development}/latest/{manifest|firmware}.bin`
from GitHub Releases. Stable uses the latest non-prerelease release;
development uses the dedicated `dev-latest` tag. Source changes are not a
deployment: the Worker has not been deployed, and no OTA release assets or
signing secrets have been published.

Automatic OTA scheduling remains disabled until a persistent version/security
floor is wired into the device and production anti-rollback policy is qualified.
