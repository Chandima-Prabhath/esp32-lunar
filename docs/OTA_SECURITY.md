# OTA security model

## Release authenticity is the trust boundary

The device trusts firmware because release metadata is signed by our Ed25519
release key, not because a server presents a certificate issued by a public
certificate authority.

The canonical Rust OTA v3 manifest binds the product, board, flash layout,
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
to it. The device uses plain HTTP over TCP port 80, with a fixed hostname and
fixed channel-specific paths. It rejects redirects and unexpected response
framing. There is no TLS dependency, certificate store, certificate-expiry
logic, or trusted-clock bootstrap in the firmware.

An attacker able to intercept HTTP may observe, block, replay or corrupt
traffic. They cannot create a newly accepted firmware image without the
release-signing key. The device rejects invalid signatures, incompatible
hardware, non-increasing firmware versions, incorrect image sizes and digest
mismatches. Persistent anti-rollback state is required so an old valid signed
release cannot be installed after a newer one.

This choice is valid only while the OTA endpoint serves public objects and
does not require secrets. If the hosting provider forces HTTPS or redirects
HTTP requests, the device must fail closed. Do not add an unverified-TLS mode,
a silent HTTPS-to-HTTP fallback, or redirect following as a workaround.
Hosting compatibility must be proven before enabling updates.

## Activation and recovery

The bootloader's A/B rollback mechanism remains responsible for trying the new
image and reverting if it fails health confirmation. The application must
confirm a pending image only after its essential startup checks succeed.
Production anti-rollback must use a monotonic hardware-backed security version
(e.g. the supported ESP32 eFuse secure-version mechanism), not an ordinary
rewritable settings journal.

OTA remains unscheduled until plain-HTTP hosting, transport failure injection,
interrupted-update recovery, physical hardware identity and rollback tests are
complete. Physical eFuse burns remain disabled and require separate explicit
authorization.
