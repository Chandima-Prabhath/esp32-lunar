# ESP32 Lunar Rust firmware

This is the sole device-firmware implementation for the Moon Lamp product.
The workspace separates portable product logic (`lunar-core`) from ESP-HAL,
Embassy, network, flash, board and control adapters.

## Implemented foundations

- `no_std` firmware on ESP-HAL with Embassy task scheduling and networking.
- Classic ESP32 Wi-Fi station, DHCP, reconnect backoff and bounded local HTTP
  control server.
- Power, brightness, steady/breathing/pulse scenes and HTML control panel. LED
  output is simulated until the physical interface is selected.
- Versioned settings records with redundant journal slots, readback and
  power-loss-safe commits.
- Explicit chip-family build features and canonical TOML board profiles.
- Rust-native signed single-image update manifest schema v2, versioned binary
  profile identities and host release package tool.
- Nanofish no_std HTTPS client using TLS 1.3 with server-certificate
  verification deliberately disabled; TLS keys use the ESP32 hardware RNG.
- ESP-IDF partition-backed inactive-slot operations, readback verification,
  stage-specific flash errors, rollback-enabled bootloader packaging and
  emulator tests.
- Allocation-free structured UART logging with levels, module tags, uptime and
  deterministic event IDs.

## OTA integration boundary

The classic ESP32 platform downloads release assets directly from public
GitHub Releases over TLS 1.3. GitHub's release-asset redirect is restricted to
an explicit HTTPS hostname allowlist. The server certificate is not verified;
TLS provides encrypted transport only. The device verifies the manifest with
its embedded Ed25519 release key, performs device/channel preflight before
requesting the image, validates response framing and streams image chunks
into the inactive-slot transaction. The transaction verifies
length, digest, flash readback and ESP image structure before activation.

Development OTA is manually triggered on the classic ESP32 by holding the
board's BOOT button (GPIO0) for three seconds after Wi-Fi connects. The device
downloads `manifest.bin` and `firmware.bin` directly from the public
`dev-latest` GitHub Release; no Cloudflare Worker or paid hosting is required.
After the signed image is staged and selected, the firmware waits for BOOT/GPIO0
to be released, allows the UART log to drain, and then software-resets into the
candidate automatically.
Ordinary CI runs do not publish OTA releases.

The current prototype has no qualified physical board-revision reader.
Development OTA therefore uses revision 0 only as an explicit unknown-revision
sentinel for the exact `esp32-prototype` profile. MCU package/revision, flash
capacity, and the runtime partition table are still checked. Stable/production
OTA remains blocked until a real manufacturing identity source is qualified.

The installer loads a CRC-checked two-slot firmware/security version journal.
The pending candidate record is committed before boot selection changes; the
version floor is advanced only after bootloader confirmation and startup health
milestones. The journal is power-loss-safe and independent of ordinary settings
writes, but is not resistant to a full flash rewrite. Production still requires
a hardware-backed anti-rollback mechanism and runtime identity qualification.
No OTA release assets have been published by this change.

TLS certificate chain, hostname and expiry checks are intentionally absent.
TLS is encrypted transport, not server authentication. The device sends no
credentials or customer secrets. Ed25519 signatures and the signed image
digest authorize firmware; a network attacker can still observe, block, replay
or redirect transport traffic, but cannot forge an image accepted by the
signature and rollback checks.

## One-command development flashing

On Linux x86_64, you can download, verify, extract and flash the latest
validated development package in one command. No manual browser download or
extraction is needed:

```sh
curl -fsSL https://raw.githubusercontent.com/Chandima-Prabhath/esp32-lunar/experimental/firmware/rust/flash-latest.sh | bash
```

If you want to select the serial port explicitly:

```sh
curl -fsSL https://raw.githubusercontent.com/Chandima-Prabhath/esp32-lunar/experimental/firmware/rust/flash-latest.sh | bash -s -- /dev/ttyUSB0
```

The installer fetches the current package from the public
`rust-esp32-artifacts` branch, verifies every packaged file against
`SHA256SUMS`, and runs the bundled `espflash`. It requires `curl`, `tar`,
and `sha256sum` on the host. It supports Linux x86_64, matching the bundled
flasher. Review the script before running it if you prefer not to pipe remote
scripts directly into a shell.

## Host release tooling

### Generate or rotate the development signing key

This step does not require Rust. Install Python 3 and OpenSSL, then from
`firmware/rust` run:

```sh
python3 tools/generate-ota-key.py
```

The standalone script uses OpenSSL's operating-system-backed random generator
and Ed25519 implementation. It updates
`crates/lunar-core/src/crypto.rs` with the new public trust anchor and writes
the 32-byte private seed as exactly 64 hexadecimal characters (no newline) to
`.ota-development-signing-seed.hex`, with owner-only permissions. It refuses
to overwrite an existing seed. The private key is never printed.

After key generation, commit the public-key change and rebuild/reflash the
device over USB. Existing firmware contains the old public key and will reject
signatures from the new key. Then, still from `firmware/rust`, set the
repository Actions secret:

```sh
gh secret set LUNAR_OTA_DEVELOPMENT_SIGNING_KEY_HEX < .ota-development-signing-seed.hex
```

This requires the GitHub CLI authenticated with permission to manage repository
Actions secrets. Alternatively, paste the file's contents into the repository
Actions secret manually. Keep the private seed in secure local storage and
back it up securely; losing it requires another deliberate trust-anchor
rotation and device reflash.

The Rust host tool packages one ESP application image and signs one canonical
manifest. From `firmware/rust`, run:

```sh
cargo run --locked -p lunar-release -- package \
  path/to/lunar-rust-esp32.bin \
  boards/profiles/esp32-prototype.toml \
  43 1 development out/update-43
```

Set `LUNAR_OTA_DEVELOPMENT_SIGNING_KEY_HEX` to the development-only 32-byte
Ed25519 seed as 64 hexadecimal characters. The tool refuses to sign if its
derived public key does not match the trust anchor embedded in firmware.
Never commit the seed or use a production signing key in CI. Stable package
generation is disabled until production key separation and qualification are
complete.

The manual development release workflow uploads `firmware.bin` first and
`manifest.bin` last to the `dev-latest` GitHub Release. See
[OTA release operations](../../docs/OTA_RELEASES.md).

## Hardware boundary

The classic ESP32 profile describes the current 4 MiB prototype. ESP32-S3 is
compile/emulator portability only, not an approved physical board. Customer
onboarding, physical LED output, production credential protection, Secure
Boot/flash encryption and long-duration reliability validation remain open.
CI never flashes physical hardware.

## eFuse safety interlock

Physical irreversible eFuse programming is **disabled** in the checked-in
policy at `security/efuse-policy.toml`. Normal builds do not compile a physical
provisioning path. The separate `physical-efuse-provisioning` Cargo feature is
additionally blocked by the build script unless the policy is deliberately
changed and the exact acknowledgement environment variable is supplied. CI
never supplies that acknowledgement and never enables the feature.

The `efuse-emulator-model` feature exercises the monotonic secure-version bit
count and downgrade decision using an in-memory software model. It performs no
eFuse peripheral access and does not claim to validate ESP-IDF bootloader
enforcement or physical fuse programming. Those require a separately approved
hardware qualification step. Do not change the policy or burn fuses without
explicit production authorization.
