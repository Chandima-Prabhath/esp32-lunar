# OTA release operations

## Current development release path

OTA delivery uses public GitHub Releases directly:

- GitHub Releases stores the signed `manifest.bin` and `firmware.bin` assets.
- The ESP32 connects to `github.com` over TLS 1.3, then follows a redirect only
  to the explicitly allowed HTTPS GitHub asset hosts
  `release-assets.githubusercontent.com` or `objects.githubusercontent.com`.
- The TLS server certificate is deliberately not verified. TLS provides
  encrypted transport, not server authentication.
- Firmware authenticity is still mandatory: the device verifies the Ed25519
  signature over the canonical manifest and verifies the downloaded image
  digest before activation. Version-floor and bootloader rollback checks remain
  in force.

No Cloudflare Worker, custom hosting account, or paid hosting service is
required for device OTA.

Ordinary pushes and CI runs do not create OTA releases.

## Manifest identity migration

The new manifest schema uses versioned 128-bit binary identifiers derived from
the full product, board and flash-layout names in the canonical board profile.
It no longer stores or compares truncated human-readable strings. This is a
clean protocol break: firmware already installed on prototype devices cannot
parse the new manifest. Each existing device needs one USB firmware update
before it can use the new OTA protocol. No legacy compatibility parser is
retained.

## Signing key setup

Generate a fresh development keypair without installing Rust. Install Python 3
and OpenSSL, then from `firmware/rust` run
`python3 tools/generate-ota-key.py`. The script updates the Rust firmware
trust anchor and writes the private seed to an ignored, owner-only local file
as exactly 64 hexadecimal characters (no newline). Commit the public-key
change, rebuild and USB-flash the device before publishing any OTA signed with
the new key. Then set the repository Actions secret with
`gh secret set LUNAR_OTA_DEVELOPMENT_SIGNING_KEY_HEX < .ota-development-signing-seed.hex`
(or paste the file contents into GitHub Actions Secrets manually).

Before the first OTA release, add a repository Actions secret named
`LUNAR_OTA_DEVELOPMENT_SIGNING_KEY_HEX`. Its value is the 32-byte Ed25519
signing seed as exactly 64 hexadecimal characters. This must be a development-only key, never the production key. It must derive the public key embedded in `firmware/rust/crates/lunar-core/src/crypto.rs`.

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

After a successful device-side download and activation, power-cycle the lamp
to boot the candidate. The bootloader rollback path and firmware confirmation
journal determine whether the candidate is retained.

## Prototype identity limitation

The current prototype has no qualified physical board-revision reader. The
development profile uses revision `0` only as an explicit unknown-revision
sentinel. MCU family/package/revision, flash capacity, and the actual partition
table are still checked. This exception applies only to the exact
`esp32-prototype` profile and the development channel. Stable/production OTA
remains blocked until a real manufacturing identity source is implemented and
qualified.

## Production release status

Stable delivery is intentionally not enabled yet. The current embedded trust
anchor and signing workflow are development-only; production requires a
separate trust anchor/keyring and offline key custody. A production profile,
manufacturing identity checks, persistent version/security floor, physical
board qualification and explicit promotion to `main` are required before
publishing stable firmware.

CI never flashes physical hardware, deploys a service, programs eFuses, or
publishes a production release.
