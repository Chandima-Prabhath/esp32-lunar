# OTA release operations

## Current delivery path

The firmware requests public GitHub Release assets directly. It first requests the release URL on `github.com`, then follows the release-asset redirect only when the destination uses HTTPS port 443 and an explicitly allowlisted hostname. The current firmware transport does not use the Cloudflare Worker in `relay/`.

TLS 1.3 is used with server-certificate verification deliberately disabled. The Ed25519 signature on `manifest.bin` and the signed image digest authorize firmware. This is an explicit project decision. Do not send secrets or customer data over OTA.

## Development signing key

The development signing seed is stored only in the repository Actions secret `LUNAR_OTA_DEVELOPMENT_SIGNING_KEY_HEX`. It must match the public trust anchor embedded in firmware. Never commit the seed, pass it as a command-line argument or print it in logs.

The helper `firmware/rust/tools/generate-ota-key.py` can generate a development keypair and update the firmware public trust anchor. Rotating that anchor requires a deliberate firmware update; existing devices will not automatically trust a new key.

## Publishing a development OTA

Signed development OTA publishing is a manual GitHub Actions workflow dispatch on `experimental`. The operator must explicitly set `publish_ota=true`, provide the next firmware version and supply the configured development signing secret. The workflow builds and validates the application image, creates the signed package and updates the `dev-latest` release.

Ordinary pushes, pull requests and CI runs do not publish signed OTA releases. A successful CI push may publish a separate USB-flashing package to `rust-esp32-artifacts`; that artifact is not an OTA release.

Do not publish a signed OTA release unless explicitly authorized. Do not deploy the legacy Worker, flash hardware, program eFuses or promote a production release as part of routine CI.

## Manifest migration

Manifest schema v2 uses versioned binary product, board and layout identifiers. Prototype firmware using the previous text-ID schema requires a one-time USB update before it can consume schema-v2 OTA packages. No legacy OTA parser is retained.

## Production release status

Stable release publishing is not enabled. Production requires a production board profile and identity source, production signing-key custody, qualified rollback/anti-rollback, authenticated local control, protected credential storage, final LED hardware, physical OTA and 24/7 reliability qualification, and explicit approval.
