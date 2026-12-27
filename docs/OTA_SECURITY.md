# OTA transport security

## Authenticated time bootstrap

The device sends a fresh 32-byte hardware-RNG nonce to the Worker at
`/time/v1/<lowercase-hex-nonce>`. The Worker returns a fixed 116-byte
statement containing the protocol magic/version, Unix time, echoed nonce, and
an Ed25519 signature over a domain-separated 52-byte statement.

The device checks exact framing, supported time range, nonce equality, and the
signature against a dedicated public key before publishing the value to the TLS
clock. The bootstrap TLS connection may use encryption without certificate
verification because it carries no credentials and the signed nonce-bound
response independently authenticates both the server and time. It must never
accept HTTP Date, ordinary NTP, or an unsigned response as a clock source.

The Worker requires the out-of-band Cloudflare secret
`TIME_SIGNING_KEY_PKCS8`, containing base64-encoded Ed25519 PKCS#8 DER. The
private key is not stored in this repository. Configure it with Wrangler or the
Cloudflare dashboard before deploying the Worker. Missing or invalid key
material fails closed with HTTP 503.

## Validated OTA TLS

The initial trust anchor is the self-signed Google Trust Services GTS Root R4
certificate (DER), SHA-256 fingerprint:

`34:9D:FA:40:58:C5:E2:63:12:3B:39:8A:E7:95:57:3C:4E:13:13:C8:3F:E6:8F:93:55:6C:D5:E8:03:1B:3C:7D`

The TLS verifier validates the certificate chain, exact hostname, certificate
validity dates using authenticated time, and TLS handshake signatures. The
Cloudflare edge may change certificate authorities; this single initial root
is not a complete Cloudflare CA bundle. Before enabling OTA, inspect the live
chain for the exact account-specific Worker hostname and expand the trust policy
to the approved roots it actually uses. Unknown roots must fail closed.

## OTA activation gate

No update is enabled merely because the parser, signer, or flash transaction
exists. Production OTA remains disabled until authenticated-time networking,
validated TLS, bounded HTTP streaming, signed metadata verification, image
download, flash readback, hardware-backed anti-rollback, and first-boot health
confirmation are connected and exercised together.
