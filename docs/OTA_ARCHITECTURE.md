# Rust-native OTA architecture

**Branch:** `experimental`  
**Protocol:** signed single-image manifest schema v2  
**Physical qualification:** incomplete

## Hardware and partition layout

The current physical prototype is a classic ESP32 with 4 MiB flash. The development partition layout contains a factory image, two OTA slots, OTA metadata, PHY data, a legacy configuration migration region, `lunar_cfg` and NVS. The current OTA slots are each 0x120000 bytes. The canonical source is `firmware/rust/boards/partitions/esp32-4mb.csv`; do not duplicate partition constants without updating and validating that source.

The ESP32-S3 profile is compile/emulator portability only, not approved physical hardware. Manufacturing may select a different MCU or board; profile and runtime compatibility checks must gate that change.

## Signed manifest

The canonical signed manifest is 216 bytes: a 152-byte schema-v2 body and a 64-byte Ed25519 signature. It binds product, board and layout identifiers, MCU family/variant, silicon and hardware revision ranges, flash capacity, bootloader ABI, channel, firmware/security versions, image length and SHA-256 digest.

The device verifies the release signature and compatibility constraints before requesting the image or erasing the inactive slot. It validates response framing, streams bounded fragments, verifies received length and digest, reads the image back, validates the ESP image and only then activates the candidate.

## Transport and trust boundary

The device uses Nanofish 0.18.0 over Embassy TCP/DNS to request public GitHub Release assets. It first requests the release URL on `github.com`, accepts a single redirect only when the destination is HTTPS on port 443 and the hostname is in the explicit release-asset allowlist, then requests the asset. Image data is streamed into the OTA transaction through a bounded sink.

The TLS client is deliberately constructed with `HttpTlsClient::unverified`. This is an explicit project decision: certificate-chain, hostname and expiry verification are not required for this product's selected threat model. TLS provides encryption only. Do not send credentials, customer data, bearer tokens or signing secrets over OTA.

Firmware authenticity comes from the Ed25519 signature and signed image digest, not from TLS or the hosting provider. An active intermediary can impersonate the transport, deny service, redirect within the allowed policy or replay old signed objects, but cannot create a newly accepted modified image without the signing key. Version-floor and compatibility checks remain important. Do not add certificate verification as an assumed requirement or silently change this design decision.

## Installation and recovery

1. Wait for Wi-Fi link and DHCP readiness.
2. Resolve and connect to the fixed GitHub release origin.
3. Resolve the release-asset redirect and enforce the HTTPS host/port allowlist.
4. Download and parse the fixed-size signed manifest.
5. Verify the Ed25519 signature, product/board/MCU/flash/layout/bootloader compatibility, channel and version floor.
6. Connect to the asset endpoint and validate response status, content length and content type before starting flash writes.
7. Stream the image through fixed buffers into the inactive slot.
8. Verify exact length, digest, flash readback and ESP image structure.
9. Persist pending-candidate state before changing boot selection.
10. Activate the candidate while bootloader rollback remains armed.
11. Confirm only after required startup health milestones; otherwise allow rollback.

Failures before activation leave the active slot selected. Partial writes affect only the inactive slot. The two-slot version journal is power-loss-aware but is not resistant to a full flash rewrite; it is not hardware-backed anti-rollback.

## Current transport observation

On 2026-12-28, physical Wi-Fi association and DHCP succeeded, but the GitHub HTTPS request failed with Nanofish's `TcpError(Other)`. The previous instruction-prohibited panic did not recur. The cause is not yet isolated. See [ESP32 OTA validation](ESP32_OTA_VALIDATION.md).

## Remaining engineering work

- Isolate the `TcpError(Other)` source across Nanofish, embedded-tls, Embassy TCP and esp-radio.
- Compare alternative no_std HTTP/TLS integrations only after establishing a reproducible baseline.
- Keep the signed manifest, bounded streaming, compatibility preflight and inactive-slot transaction intact during transport experiments.
- Complete physical end-to-end OTA and interrupted-update recovery qualification.
- Complete runtime board-revision identification and hardware-backed anti-rollback design for production.
- Qualify local control authentication, credential protection, LED hardware, power/thermal behavior and manufacturing recovery.

TLS certificate verification is not an outstanding item in this list because it is not a project requirement.
