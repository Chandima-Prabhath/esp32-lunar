# Rust OTA release tool

The `lunar-release` host tool packages one ESP-IDF application image into the
Rust-native signed update format. It reads the canonical board TOML profile,
computes the image SHA-256, signs the canonical 152-byte manifest body and
writes:

- `manifest.bin` — 152-byte manifest plus 64-byte Ed25519 signature.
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

Set `LUNAR_OTA_SIGNING_KEY_HEX` in the process environment to the 32-byte
Ed25519 signing seed encoded as 64 hexadecimal characters. The tool refuses
to package if the derived public key does not match the trust anchor embedded
in firmware. Never commit the seed, print it, pass it as a command-line
argument, or expose it to CI.

This tool does not publish or deploy an update endpoint. It does not create
separate A/B payload copies. The device selects the inactive slot itself.
