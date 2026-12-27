# Rust OTA release tool

The `lunar-release` host tool packages one ESP-IDF application image into the
Rust-native signed update format (manifest schema v2). It reads the canonical board TOML profile,
computes the image SHA-256, derives versioned 128-bit binary product/board/layout IDs from the full human-readable profile names, signs the canonical 152-byte manifest body and writes:

- `manifest.bin` — 152-byte manifest body plus 64-byte Ed25519 signature (216 bytes total).
- `firmware.bin` — the single application image.
- `SHA256SUMS` — integrity checks for both package files.
- `release-info.txt` — human-readable release identity.

Build/run from `firmware/rust`:

```sh
cargo run --locked -p lunar-release -- package \
  path/to/lunar-rust-esp32.bin \
  boards/profiles/esp32-prototype.toml \
  43 1 development out/update-43
```

Set `LUNAR_OTA_DEVELOPMENT_SIGNING_KEY_HEX` in the process environment to the 32-byte
Ed25519 development signing seed encoded as 64 hexadecimal characters. Stable
package generation is deliberately disabled until production key separation
and qualification are complete. The tool refuses
to package if the derived public key does not match the trust anchor embedded
in firmware. Existing prototype firmware uses the previous text-ID manifest schema and must be updated once over USB before it can accept this new manifest format; no legacy OTA compatibility path is retained. Never commit the seed, print it, pass it as a command-line argument, or expose it to CI.

This tool does not publish or deploy an update endpoint. It does not create
separate A/B payload copies. The device selects the inactive slot itself.

## Publishing development OTA

The repository workflow can publish the two files as GitHub Release assets
after a manual `workflow_dispatch` on `experimental`. Set
`publish_ota=true`, provide a monotonically increasing `firmware_version`,
and keep `security_version=1` until hardware anti-rollback is approved.

Before publishing, configure the repository Actions secret
`LUNAR_OTA_DEVELOPMENT_SIGNING_KEY_HEX` with the 64-character hexadecimal Ed25519 seed
that corresponds to the public key embedded in firmware. The seed is never
stored in the repository or passed on a command line. The job validates the
image/profile/key, uploads `firmware.bin` first and `manifest.bin` last, and
updates the `dev-latest` release. The Worker serves those exact asset names.

This is a manual publishing workflow, not a deploy. It does not deploy the
Cloudflare Worker, flash hardware or program eFuses. Stable releases remain
blocked until a production board profile and production qualification exist.
