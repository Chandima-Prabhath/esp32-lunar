# OTA release operations

## Current development release path

OTA delivery uses only free/public infrastructure already selected for the
project:

- GitHub Releases stores the signed `manifest.bin` and `firmware.bin` assets.
- The existing Cloudflare Worker proxies those assets over HTTPS.
- The device does not verify the TLS certificate. The embedded Ed25519 public
  key is the firmware trust anchor; the manifest authenticates the image digest
  and device compatibility fields.

Ordinary pushes and CI runs do not create OTA releases.

## Signing key setup

Before the first OTA release, add a repository Actions secret named
`LUNAR_OTA_DEVELOPMENT_SIGNING_KEY_HEX`. Its value is the 32-byte Ed25519 signing seed as
exactly 64 hexadecimal characters. This must be a development-only key, never the production key. It must derive the public key already
embedded in `firmware/rust/crates/lunar-core/src/crypto.rs`.

Never commit this seed, put it in a workflow input, pass it as a command-line
argument, or print it in logs. The release tool refuses to package an image if
the derived public key differs from the firmware trust anchor. Key rotation is
a separate deliberate firmware migration.

## Publishing a development OTA

1. Open GitHub Actions and run **Rust firmware CI** on the `experimental`
   branch.
2. Set `publish_ota` to true.
3. Set `firmware_version` to the next monotonically increasing integer.
4. Keep `security_version` at `1` until the hardware-backed anti-rollback
   policy has been approved and qualified.
5. The workflow builds the standalone ESP32 application image, validates it
   against the prototype board profile, signs the canonical manifest, and
   updates the `dev-latest` prerelease.

The workflow uploads the image first and the manifest last. If an update is
interrupted during that sequence, the previous manifest will not match the
replacement image; the device rejects the mismatch rather than installing it.

The Worker exposes:

- `/rust-v3/development/latest/manifest.bin`
- `/rust-v3/development/latest/firmware.bin`

A versioned development release can also be addressed by its `v<number>` tag.

## Production release status

Stable delivery is intentionally not enabled yet. The current embedded trust anchor and signing workflow are development-only; production requires a separate trust anchor/keyring and offline key custody. The current board profile is
a development prototype with `release_channel = "development"`. A production
profile, manufacturing identity checks, persistent version/security floor,
physical board qualification and explicit promotion to `main` are required
before publishing stable firmware.

The Worker source is not deployment. No Worker deployment, device flashing,
physical eFuse programming or production release is performed by this workflow.
