# OTA security model

## Release authenticity is the trust boundary

The device trusts firmware because release metadata is signed by our Ed25519
release key, not because a server presents a certificate issued by a public
certificate authority.

The canonical Rust OTA manifest schema v2 binds versioned 128-bit binary product, board and layout identifiers,
MCU family and variant, supported hardware and silicon revisions, bootloader
ABI, release channel, firmware and security versions, image size, and SHA-256
image digest. The device verifies the signature and all compatibility
constraints before erasing or writing the inactive slot. It streams the image
through fixed-size buffers, checks the digest, reads the written image back,
validates the ESP image structure, and only then changes the boot selection.

The private release-signing key must remain outside the firmware, repository,
public Worker and ordinary CI logs. Release signing needs controlled custody,
offline or hardware-backed key storage, rotation/revocation procedures, and
explicit approval for stable releases. The public verification key is embedded
in firmware.

## Transport is deliberately untrusted

The OTA endpoint carries only public signed metadata and firmware bytes. The
device does not send Wi-Fi credentials, customer data or authentication secrets
to it. The device uses TLS over TCP port 443 to GitHub Releases and explicitly
allowlisted asset hosts. The current client is constructed in unverified mode:
traffic is encrypted, but server certificates and hostnames are not
authenticated. The client rejects unexpected redirect targets and response
framing. A verified TLS path and trusted-clock bootstrap remain required
before production.

An attacker able to intercept the connection may block, replay or corrupt
traffic and can impersonate the unverified TLS endpoint. They cannot create a newly accepted firmware image without the
release-signing key. The device rejects invalid signatures, incompatible
hardware, non-increasing firmware versions, incorrect image sizes and digest
mismatches. Persistent anti-rollback state is required so an old valid signed
release cannot be installed after a newer one.

The current unverified-TLS mode is a temporary development tradeoff,
not a production security posture. Do not send secrets over OTA. Do not add a
silent HTTPS-to-HTTP fallback or broaden the redirect allowlist. Implement
certificate and hostname verification with a trusted clock before production.

## Local control plane

The current TCP port 80 control server is an unauthenticated local-network API.
Its state-changing routes use GET requests, so any device or person with access
to the same Wi-Fi network can change lamp power, brightness and scene. Do not
port-forward this service or expose it to the public internet. Before commercial
deployment, replace state-changing GET routes with authenticated requests,
define per-device credential provisioning and rotation, and add request-rate
and parser limits. This is a production security blocker, not a feature to
silently work around in firmware.

## Activation and recovery

The bootloader's A/B rollback mechanism remains responsible for trying the new
image and reverting if it fails health confirmation. The application must
confirm a pending image only after its essential startup checks succeed.
Production anti-rollback must use a monotonic hardware-backed security version
(e.g. the supported ESP32 eFuse secure-version mechanism), not an ordinary
rewritable settings journal.

OTA remains unscheduled until verified TLS, transport failure injection,
interrupted-update recovery, physical hardware identity and rollback tests are
complete. Physical eFuse burns remain disabled and require separate explicit
authorization.
