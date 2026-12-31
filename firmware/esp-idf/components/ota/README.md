# Native OTA foundation

This component parses and verifies the canonical fixed-width Rust V1 signed
manifest. It does not yet download images, write flash, activate an OTA slot,
or publish releases.

The parser enforces exact framing, canonical identifiers, reserved-zero bytes,
supported channels and bounded image sizes. Ed25519 verification uses the
release public key and the exact `MOONLAMP-UPDATE-MANIFEST-V1\0` domain.
No network or flash operation is performed here.
