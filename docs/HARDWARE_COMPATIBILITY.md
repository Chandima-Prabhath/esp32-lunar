# Hardware Compatibility and OTA Contract

**Status:** Architecture decision — implementation required  
**Working branch:** `dev`  
**Contract generation:** OTA v2  
**Production status:** No production devices exist; the current ESP32 is a development unit.

## 1. Decision

Replace the prototype OTA contract outright. There is no deployed-device compatibility requirement and no reason to carry a legacy parser, dual-format relay, or migration mode in the firmware.

The current development ESP32 will be reinstalled over USB with the new bootloader, flash layout/state format, and firmware when the replacement is complete and tested. Do not attempt to upgrade the prototype in place through the old OTA protocol.

The OTA v2 contract is the only supported contract after cutover. Old manifest files and old metadata bundles are not accepted.

## 2. Security and compatibility goals

The design has two separate responsibilities:

1. **Authenticity and integrity:** the application verifies a signed release descriptor before any flash erase, then verifies the bytes read back from the inactive slot against the signed digest.
2. **Compatibility and boot safety:** the bootloader independently checks the installed image's embedded target descriptor against the bootloader's compiled product, board, MCU, flash-layout, and ABI constraints before loading its segments.

The bootloader's descriptor check is an independent compatibility guard, not a substitute for secure boot. The current ESP32 development board has Secure Boot and flash encryption disabled. A person with physical flash access can replace unsigned bootloader/application contents. Production authenticity against physical attackers requires a separate secure-boot/key-provisioning design.

## 3. Device compatibility identity

Every firmware build and bootloader is built for one explicit board profile. The current development profile is:

| Identity | Current value |
|---|---|
| Product | `moonlamp` |
| Board | `generic-esp32-devkit-30pin` |
| MCU family | `esp32` |
| MCU variant | `ESP32-D0WD-V3` |
| Flash capacity | minimum 4,194,304 bytes |
| Flash layout | `lunar-esp32-ab-v1` |
| Bootloader ABI | 1 |

The generic board ID is a development-only identity, not a future production board identity. A production PCB must receive its own board ID even if it uses the same MCU.

The firmware and bootloader must compile the same identity constants from one generated/validated board configuration. Do not maintain independent handwritten copies that can drift. Runtime silicon and flash detection must agree with the compiled target; unknown or contradictory results disable OTA and prevent an incompatible image from booting.

A board ID is a declared board identity, not proof that a particular PCB was physically manufactured correctly. GPIO/electrical verification remains a manufacturing and hardware-test responsibility.

## 4. OTA v2 signed release descriptor

### 4.1 Encoding decision

Use a fixed-layout, little-endian binary descriptor rather than an extensible text parser on the constrained device. Host tooling owns encoding/decoding and human-readable inspection. The device validates exact lengths, schema version, reserved bytes, enumerations, and numeric bounds.

The metadata asset is one bounded binary object:

| Field | Size | Meaning |
|---|---:|---|
| Magic | 8 bytes | ASCII `LUNAROTA` |
| Envelope version | 2 bytes | Little-endian; currently 2 |
| Descriptor length | 2 bytes | Exact fixed descriptor size for this schema |
| Descriptor | fixed | OTA v2 descriptor bytes |
| Signature | 64 bytes | Raw Ed25519 signature |

No trailing bytes are permitted. No separate text signature file is used. The relay serves this object unchanged and must enforce a strict maximum response size.

The signature input is domain-separated:
`"MOONLAMP-OTA-MANIFEST-V2\\0" || descriptor_bytes`

The descriptor is signed in its entirety. Compatibility identity, release channel, version, artifact sizes, and artifact hashes are therefore authenticated together.

### 4.2 Required descriptor fields

The OTA v2 descriptor contains, in a documented fixed order:

- Descriptor schema version and descriptor byte length.
- Product ID.
- Exact board ID.
- Minimum and maximum supported hardware revision.
- MCU family and exact MCU variant identifiers.
- Minimum flash capacity in bytes.
- Exact flash-layout identifier.
- Required bootloader ABI.
- Firmware version.
- Release channel (`development` or `stable`).
- Slot A image byte length and SHA-256 digest.
- Slot B image byte length and SHA-256 digest.
- Reserved bytes, which must be zero.

All identifiers use bounded fixed-width ASCII fields, NUL-padded and required to contain a valid non-empty identifier. Unknown enum values, invalid padding, non-zero reserved bytes, unsupported schema versions, incorrect descriptor lengths, and out-of-range values are rejected.

The exact byte offsets, widths, enum assignments, and maximum values must be defined once in a shared format specification and covered by host golden-vector tests before device implementation begins.

### 4.3 Compatibility policy

The device accepts an update only if every condition is true:

- Signature verifies against the firmware's trusted Ed25519 public key.
- Descriptor and envelope are structurally exact and supported.
- Product ID matches exactly.
- Board ID matches exactly.
- Detected/compiled hardware revision is within the declared inclusive range.
- Detected MCU family and variant match exactly.
- Actual flash capacity is at least the declared minimum.
- Flash-layout ID matches exactly.
- Installed bootloader ABI equals the required ABI.
- Release channel equals the device's provisioned channel.
- Firmware version passes the explicit version policy.
- Both slot image sizes are non-zero and within the slot bounds.
- The currently running slot is known and the candidate is the inactive slot.

Any unknown, missing, malformed, or contradictory identity is a hard rejection. No wildcard board IDs, generic MCU families, best-effort fallbacks, or implicit compatibility are allowed in production releases.

The server may filter releases for convenience, but device-side validation is authoritative.

## 5. Application image descriptor and bootloader checks

Each relocated slot image carries a compact fixed-layout image descriptor at a defined, aligned location immediately after the ESP32 image header and before loadable segments. The descriptor includes:

- Descriptor magic and format version.
- Product, board, hardware-revision range, MCU family and variant.
- Minimum flash capacity.
- Flash-layout ID and required bootloader ABI.
- Firmware version and slot image length.
- Descriptor checksum and reserved-zero fields.

The release tool inserts this descriptor into both slot-specific images and calculates the final image digest after relocation and descriptor insertion. The signed OTA release descriptor contains those final digests.

Before loading any image, the bootloader validates the image descriptor, exact board/product/MCU identity, hardware revision policy, flash capacity, layout ID, ABI, image bounds, descriptor checksum, ESP32 image structure, segment ranges, and image checksum. It must reject the candidate and try the other slot without executing any candidate segment if any check fails.

The bootloader must validate the descriptor before copying any image segment into RAM. It must not rely on application-side validation having occurred.

The descriptor checksum detects accidental corruption; it is not a cryptographic authenticity mechanism. Secure boot is a separate production requirement.

## 6. Flash layout and boot state

The current A/B map is retained for the first OTA v2 implementation, but its identity becomes explicit and immutable within the board configuration:

| Offset | Region |
|---:|---|
| `0x1000` | second-stage bootloader |
| `0x8000` | redundant boot-state sectors |
| `0xA000` | device configuration |
| `0x11000` | slot A |
| `0x201000` | slot B |
| Slot size | `0x1E0000` bytes each |

The boot-state format is versioned independently from the OTA manifest and bootloader ABI. It must contain a magic value, format version, monotonic sequence, active slot, transition state, pending firmware version, rejected firmware version, and CRC. Unknown state versions or invalid values are treated as invalid records. Redundant-sector updates must preserve one valid record across power loss.

The new boot-state format is not required to decode old prototype records. USB reinstallation initializes the new state.

## 7. Update transaction

The OTA application follows this order:

1. Determine the running slot and actual device identity.
2. Fetch one bounded metadata object.
3. Validate envelope, descriptor structure, signature, channel, version, and complete hardware compatibility.
4. Confirm any previously successful pending image according to the defined state machine.
5. Select only the inactive slot.
6. Erase only the inactive slot, bounded by the signed image size and slot capacity.
7. Download the exact signed image length; reject truncation and unexpected trailing bytes.
8. Write in bounded chunks.
9. Read the image back from flash and compute SHA-256.
10. Compare the digest with the signed descriptor.
11. Validate the image descriptor and ESP32 image structure before marking it pending.
12. Atomically write the pending boot state.
13. Restart.
14. Bootloader independently validates the candidate before loading it.
15. Candidate firmware must confirm within the defined timeout; otherwise bootloader rolls back.

No compatibility, signature, size, or format rejection may occur after the inactive slot has begun erasing. Any failure before the pending-state commit leaves the active slot unchanged.

## 8. Release channel and relay

- `stable` devices receive only stable artifacts produced by the protected `main` release workflow.
- `development` devices receive only development artifacts from a separate development feed.
- The channel is provisioned as device configuration/identity and is not changed by a manifest.
- The production relay serves only the stable metadata object and its versioned image artifacts.
- The relay is untrusted transport. It holds no signing private key and cannot create or modify a valid release.
- The release tool validates the board profile, image descriptor, slot sizes, and hashes before signing.
- CI must never publish a `dev` artifact as the latest stable release.

## 9. Signing-key handling

- Keep the Ed25519 private key outside the repository and outside the device.
- Keep the public key in the firmware source/build configuration.
- Signing must use a protected CI secret or a controlled offline release process.
- Never print or upload the private key in CI logs or artifacts.
- Key rotation is a deliberate firmware/bootloader trust-root update, not an ordinary release operation.
- Before production, document offline backup, access control, compromise response, and recovery procedures.
- Do not enable irreversible secure-boot/eFuse settings on the development ESP32 as part of this work.

## 10. Test requirements

Host tests must cover:

- Golden binary descriptor vectors and signature vectors.
- Valid descriptor acceptance.
- Wrong product, board, revision, MCU family, MCU variant, flash size, layout, ABI, channel, and version rejection.
- Invalid magic, lengths, schema, enum values, identifier padding, reserved bytes, overflow, and truncation.
- Signature tampering and every compatibility-field tampering.
- Zero, oversized, truncated, and digest-mismatched images.
- Image descriptor corruption and mismatch.
- Boot-state encode/decode, invalid CRC, invalid state values, sequence selection, and power-loss-safe sector transitions.
- Release tooling refusal to sign incomplete or incompatible profiles.

Bootloader tests must exercise valid and invalid image descriptors and prove that no image segment is copied before compatibility checks complete. Hardware-in-the-loop tests must cover power interruption during erase/write/state commit, failed confirmation, fallback, and USB recovery.

## 11. Cutover plan

1. Implement the binary descriptor format and golden vectors in host Go tooling.
2. Implement the host compatibility validator and release-tool validation.
3. Implement the device-side bounded parser and signature verification.
4. Implement image descriptor insertion and validation.
5. Implement bootloader-side descriptor and hardware checks.
6. Update relay and stable release workflow to serve the new single-object metadata contract.
7. Run all host, CI, static, memory, image-size, and bootloader checks.
8. Reinstall the development ESP32 over USB using the repository's controlled flashing script.
9. Verify OTA installation, confirmation, rollback, and recovery on the physical unit.

Do not flash the development board until the new bootloader, firmware, image format, release tooling, and recovery procedure pass their automated checks. Never use `tinygo flash`; it overwrites the custom bootloader.

## 12. Non-goals

- No support for the old five-field text manifest.
- No dual-format parser or legacy relay route.
- No compatibility shim for the prototype boot-state record.
- No universal firmware image spanning unrelated boards/MCUs.
- No claim that descriptor checks provide secure boot.
- No speculative support for future MCUs before their actual hardware and build targets are selected.
