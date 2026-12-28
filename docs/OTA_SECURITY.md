# OTA security model

## Firmware authenticity

The device authorizes firmware using an Ed25519 signature over the canonical Rust OTA manifest. The signed manifest binds product, board and layout identifiers, MCU and revision compatibility, bootloader ABI, release channel, firmware/security versions, image size and SHA-256 digest.

The device verifies the signature and compatibility constraints before erase, streams into the inactive slot, verifies the digest and flash readback, validates the ESP image and only then changes boot selection. The private signing key must remain outside the repository, firmware, logs and ordinary workflow inputs. Development and production signing keys must remain separate.

## Transport decision

The OTA endpoint carries public signed metadata and firmware bytes. The device uses TLS 1.3 with server-certificate verification deliberately disabled. This is an explicit project decision, not an accidental omission or an open production requirement.

TLS therefore provides encryption but not authenticated server identity. An active intermediary may impersonate the server, deny service, corrupt traffic or replay old signed objects. It cannot forge an accepted modified firmware image without the release-signing key. The signed version floor and compatibility checks mitigate unauthorized downgrade/target changes, subject to the current limits of flash-backed anti-rollback state.

Never send Wi-Fi credentials, customer data, bearer tokens or signing secrets over OTA. Do not silently fall back to plaintext HTTP or broaden the redirect allowlist.

## Local control plane

The TCP port 80 control server is currently unauthenticated and has state-changing GET routes. Any device/person with access to the same Wi-Fi network may be able to change lamp state. Do not port-forward or expose this API to the public internet. Authenticated local control, safe state-changing methods, per-device credential provisioning and request limits remain production work.

## Activation and recovery

The bootloader A/B rollback mechanism remains responsible for trying a new image and reverting if it fails health confirmation. The application must confirm a pending image only after essential startup checks succeed.

The current two-slot firmware/security-version journal survives ordinary settings writes and is designed for interrupted-update recovery, but it can be rewritten with a full flash rewrite. A hardware-backed monotonic anti-rollback mechanism remains a production design/qualification item.

Physical eFuse programming remains disabled and requires separate explicit approval. See [POLICIES.md](../POLICIES.md).
