# ESP32 Lunar

ESP32 Lunar is the Rust firmware platform for the Moon Lamp product. **Rust is
the sole device-firmware and OTA release implementation.** The active workspace
is `firmware/rust/`.

## Repository layout

- `firmware/rust/`: `no_std` ESP32 firmware and Cargo workspace.
- `firmware/rust/crates/lunar-core`: portable product, manifest and OTA transaction logic.
- `firmware/rust/src/platform`: ESP-HAL, Embassy, board, flash and network adapters.
- `firmware/rust/boards`: canonical TOML hardware profiles and partition layouts.
- `relay`: Cloudflare Worker source and tests for the Rust OTA v3 release assets.
- `docs`: architecture, release operations, CI, production readiness and technical-debt register.
- `POLICIES.md`: authoritative security, release and manufacturing policies.

There is no TinyGo device runtime or Go OTA release tool.

## Branch model

- `experimental`: active engineering; independent development commits happen here.
- `dev`: integration branch; changes arrive as coherent tested integrations, not independent feature work.
- `main`: production branch only; promotion requires explicit owner approval and production qualification.

## Firmware foundations

- `no_std` Rust using ESP-HAL and Embassy.
- Classic ESP32 Wi-Fi station, DHCP, reconnect backoff and local HTTP control app.
- Power, brightness, steady/breathing/pulse scenes; LED output remains simulated pending final hardware selection.
- Versioned journaled settings with readback and power-loss-safe commits.
- Explicit MCU build features, canonical board profile and partition geometry checks.
- Signed single-image OTA manifest, Ed25519 trust anchor, SHA-256 image digest and ESP image validation.
- TLS 1.3 transport with server-certificate verification deliberately disabled; the Ed25519 signature, not TLS, authorizes firmware.
- Fixed-buffer streaming into the inactive OTA slot, flash readback, bootloader rollback and emulator validation.

## OTA status

The Rust network client and streaming flash transaction are implemented and compile
for the classic ESP32. The client rejects redirects, ambiguous lengths, encoded
bodies and unexpected content types. It authenticates the signed manifest before
requesting the image and does not erase until the image response headers pass
validation.

Automatic OTA scheduling is **not enabled yet**. A CRC-checked two-slot
firmware/security version journal is now staged before boot selection and
committed only after startup health confirmation. It survives ordinary
settings updates and power loss, but is not resistant to a full flash rewrite.
The Cloudflare Worker source is updated but has not been deployed, and no OTA
release assets have been published.

A manually dispatched workflow can publish development OTA assets to the
`dev-latest` GitHub Release. It requires the development signing seed in the
repository Actions secret `LUNAR_OTA_DEVELOPMENT_SIGNING_KEY_HEX`. Ordinary CI
pushes do not create OTA releases. See [docs/OTA_RELEASES.md](docs/OTA_RELEASES.md).

The current trust anchor is development-only. Stable releases remain blocked
until a production board profile, production key separation/keyring, persistent
anti-rollback and hardware qualification are complete.

## Transport threat model

The device uses HTTPS to reach the existing Cloudflare Worker, but it does not
validate certificate chains, hostnames or expiry. TLS is opportunistic
encryption; an active intermediary can terminate it. No credentials, tokens or
customer data may be sent. Ed25519 signature verification and the signed image
digest prevent an unauthorized image from being installed. A network attacker
can still deny service or replay an older signed release, which is why a
persistent version floor is a production blocker.

GitHub Releases and the existing Worker are used as the no-paid-hosting
delivery path, subject to their free-tier quotas. The Worker is a byte relay,
not a signing authority.

## CI and production readiness

GitHub Actions builds the firmware, tests the portable domain/release code,
runs the Worker tests, builds the rollback-enabled ESP-IDF bootloader, and
validates rollback/confirmation in the emulator. CI caches the Xtensa toolchain,
Cargo dependencies and build outputs. See [docs/CI.md](docs/CI.md).

The development flashing package is published to the dedicated
`rust-esp32-artifacts` branch for the one-command flasher. It is not an OTA
release or a client production release.

Before production, complete persistent anti-rollback, runtime MCU/flash
identity detection, authenticated local control, protected credential storage,
customer Wi-Fi onboarding, physical LED driver, 24/7 thermal/power qualification,
production key custody and manufacturing recovery. Physical eFuse programming
remains prohibited without separate explicit approval.
