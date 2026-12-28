# Rust OTA release tool

The `lunar-release` host tool packages one ESP application image into the Rust-native signed update format (manifest schema v2). It reads the canonical board TOML profile, computes the image SHA-256, derives versioned 128-bit binary product/board/layout identifiers, signs the canonical 152-byte manifest body and writes:

- `manifest.bin`: 152-byte manifest body plus 64-byte Ed25519 signature (216 bytes total).
- `firmware.bin`: the application image.
- `SHA256SUMS`: package-file integrity hashes.
- `release-info.txt`: human-readable release identity.

## Package an image

Run from `firmware/rust`:

```sh
cargo run --locked -p lunar-release -- package \
  path/to/lunar-rust-esp32.bin \
  boards/profiles/esp32-prototype.toml \
  43 1 development out/update-43
```

Set `LUNAR_OTA_DEVELOPMENT_SIGNING_KEY_HEX` in the process environment to the 32-byte Ed25519 development signing seed encoded as 64 hexadecimal characters. The tool refuses to package if the derived public key does not match the trust anchor embedded in firmware. Stable package generation is disabled until production key separation and qualification are complete.

Existing prototype firmware using the previous text-ID manifest schema requires one USB firmware update before it can accept schema-v2 packages. No legacy OTA parser is retained.

Never commit the seed, print it, pass it as a command-line argument or expose it to ordinary CI.

## Development OTA publishing

The manual GitHub Actions workflow on `experimental` can publish a signed development package to the `dev-latest` GitHub Release. It requires `publish_ota=true`, a monotonically increasing firmware version and the development-only Actions secret `LUNAR_OTA_DEVELOPMENT_SIGNING_KEY_HEX`.

The workflow uploads the image before the manifest and validates the release assets. Ordinary CI does not publish OTA releases. This process does not deploy the legacy Cloudflare Worker, flash hardware, program eFuses or publish a stable release.

See [OTA release operations](../../../../docs/OTA_RELEASES.md).
