# OTA security model

## Release authenticity is the trust boundary

The device trusts firmware because the release metadata is signed by our
Ed25519 release key, not because a server presents a certificate issued by a
public certificate authority.

The signed OTA v2 descriptor binds the product, board, flash layout, MCU
family and variant, supported hardware and silicon revisions, bootloader ABI,
release channel, firmware version, image size, and SHA-256 image digest. The
device verifies the signature and all compatibility constraints before
erasing or writing the inactive slot. It streams the image through fixed-size
buffers, checks the digest, reads the written image back, validates the ESP
image structure, and only then changes the boot selection.

The private release-signing key must remain outside the firmware, repository,
public Worker and ordinary CI logs. Release signing needs controlled custody,
offline or hardware-backed key storage, rotation/revocation procedures, and
explicit approval for stable releases. The public verification key is embedded
in firmware.

## Transport is deliberately not a trust anchor

The OTA endpoint carries only public signed metadata and firmware bytes. The
device does not send Wi-Fi credentials, customer data or authentication secrets
to it. The transport can therefore be a simple bounded HTTP stream.

An attacker able to intercept HTTP may block updates, replay an old response,
or corrupt bytes. They cannot create a new accepted firmware image without
the release-signing key. The device rejects invalid signatures, incompatible
hardware, non-increasing firmware versions, incorrect image sizes and digest
mismatches. Persistent anti-rollback state is still required so an old valid
signed release cannot be installed after a newer one.

TLS may be added later as defence in depth for transport privacy and resistance
to network interference, but public CA certificates, certificate expiry and
network time are not prerequisites for firmware authenticity or OTA operation.
A certificate validation failure must never become a reason to weaken release
signature verification.

## Activation and recovery

The bootloader's A/B rollback mechanism remains responsible for trying the new
image and reverting if it fails health confirmation. The application must
confirm a pending image only after its essential startup checks succeed.
Production anti-rollback must use a monotonic hardware-backed security version
(e.g. the supported ESP32 eFuse secure-version mechanism), not an ordinary
rewritable settings journal.

OTA remains disabled for production until the network downloader, persistent
anti-rollback, release-key lifecycle, interrupted-update recovery and real
hardware rollback tests are complete.


## Why OTA does not use "accept any certificate" HTTPS

Accepting every server certificate is not equivalent to HTTP. It still requires
a TLS implementation, handshake buffers, cryptographic operations and
additional RAM. But because the client does not authenticate the server, an
active network intermediary can terminate the connection and present its own
certificate. The signed manifest and image digest still prevent that
intermediary from authorizing firmware, so this provides no stronger firmware
authenticity than direct HTTP.

For this product, the OTA origin carries only public release objects. It never
receives credentials, tokens, customer data or other secrets. Direct HTTP is
therefore the deliberate transport choice: smaller, simpler and easier to
qualify on the constrained ESP32. Do not add a silent HTTPS-to-HTTP fallback,
and do not follow redirects. An unexpected redirect is a transport failure.

This does not weaken the release-signature requirement. The device must verify
the Ed25519 signature and all hardware/version constraints before erasing the
inactive slot, then verify the downloaded digest and flash readback before
activation. A hostile server can deny service or replay old signed data, but
cannot create a newly authorized image. Persistent anti-rollback remains a
separate production requirement.
