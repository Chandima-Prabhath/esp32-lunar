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
| MCU silicon revision | `3.1` (encoded as 301) |
| Flash capacity | minimum 4,194,304 bytes |
| Flash layout | `lunar-esp32-ab-v1` |
| Bootloader ABI | 2 |

The generic board ID is a development-only identity, not a future production board identity. A production PCB must receive its own board ID even if it uses the same MCU.

The canonical source is `boards/<board-id>/firmware-profile.json` (schema version 2). Each profile has an explicit `platform` (`esp32` or `esp32s3`) independent of the MCU family/variant identity. Generated Go, C, and shell outputs carry that platform selection. The current build and flash scripts intentionally fail closed for `esp32s3` until its application, bootloader, and emulator backends are implemented. `go run ./tools/board generate` produces `ota/board_profile_esp32.go`, `bootloader/platform/esp32/board_profile.h`, and the board's `flash-layout.env` (including the TinyGo target). CI regenerates and compares all three so application, bootloader, release tooling, and USB flashing cannot drift. Release tooling reads the same JSON profile directly. The current classic ESP32 implementation reads the ESP32 package and silicon revision from eFuses. The S3 enum is currently a host-side descriptor/profile capability only; it does not claim an S3 runtime detector or bootloader exists. Its 4 MiB flash capacity is a verified board-profile value from read-only esptool discovery, not a live runtime JEDEC probe; this limitation must be closed or the flash component fixed by a verified production BOM before stable manufacturing releases.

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
- Inclusive minimum and maximum MCU silicon revision (major × 100 + minor; ESP32 v3.1 = 301).
- Minimum flash capacity in bytes.
- Exact flash-layout identifier.
- Required bootloader ABI.
- Firmware version.
- Release channel (`development` or `stable`).
- Slot A image byte length and SHA-256 digest.
- Slot B image byte length and SHA-256 digest.
- Reserved bytes, which must be zero.

All identifiers use bounded fixed-width ASCII fields, NUL-padded and required to contain a valid non-empty identifier. Unknown enum values, invalid padding, non-zero reserved bytes, unsupported schema versions, incorrect descriptor lengths, and out-of-range values are rejected.

### 4.4 OTA v2 descriptor byte layout

The descriptor is exactly **192 bytes**. All integers are little-endian. Offsets are zero-based.

| Offset | Width | Field | Rules |
|---:|---:|---|---|
| 0 | 2 | schema version | Must equal 2 |
| 2 | 2 | descriptor length | Must equal 192 |
| 4 | 4 | firmware version | Non-zero unsigned version |
| 8 | 2 | hardware revision minimum | Inclusive |
| 10 | 2 | hardware revision maximum | Inclusive; must be >= minimum |
| 12 | 2 | required bootloader ABI | Exact match |
| 14 | 1 | release channel | 1 = stable, 2 = development |
| 15 | 1 | MCU family | 1 = classic ESP32; 2 = ESP32-S3 |
| 16 | 2 | MCU variant | 1 = ESP32-D0WD-V3 (family 1); 2 = ESP32-S3R8 (family 2) |
| 18 | 2 | MCU silicon revision minimum | Inclusive; major × 100 + minor |
| 20 | 2 | MCU silicon revision maximum | Inclusive; must be >= minimum |
| 22 | 24 | product ID | Fixed ASCII field |
| 46 | 32 | board ID | Fixed ASCII field |
| 78 | 24 | flash-layout ID | Fixed ASCII field |
| 102 | 4 | minimum flash bytes | Non-zero |
| 106 | 4 | slot A image size | 1..slot capacity |
| 110 | 32 | slot A SHA-256 | Final relocated image |
| 142 | 4 | slot B image size | 1..slot capacity |
| 146 | 32 | slot B SHA-256 | Final relocated image |
| 178 | 14 | reserved | Every byte must be zero |

Fixed ASCII identifiers are lowercase [a-z0-9-], non-empty, NUL-terminated when shorter than the field, and zero-filled after the first NUL. A field that fills its entire width need not contain a NUL. Any non-ASCII byte, uppercase character, invalid character, empty value, or non-zero byte after a NUL is rejected.

The current prototype uses product ID moonlamp, board ID generic-esp32-devkit-30pin, flash-layout ID lunar-esp32-ab-v1, hardware revision 0 (explicitly development/unknown), MCU family 1, MCU variant 1, and MCU silicon revision 301 (v3.1). The second registered identity is family 2 / variant 2 for the ESP32-S3R8 candidate. Variant identifiers are validated together with their family; an ID from one family is never treated as a wildcard for another. Stable production releases must not target hardware revision 0.

The complete metadata object is exactly **268 bytes**: 8-byte magic, 2-byte envelope version, 2-byte descriptor length, 192-byte descriptor, and 64-byte raw Ed25519 signature. Envelope version must equal 2. The signature is Ed25519 over the exact domain-separation bytes followed by the 192 descriptor bytes. No variable-length or trailing data is accepted.



### 4.3 Compatibility policy

The device accepts an update only if every condition is true:

- Signature verifies against the firmware's trusted Ed25519 public key.
- Descriptor and envelope are structurally exact and supported.
- Product ID matches exactly.
- Board ID matches exactly.
- Detected/compiled hardware revision is within the declared inclusive range.
- Detected MCU family and variant match exactly.
- The verified board-profile flash capacity is at least the declared minimum. (For the current prototype this is a profile constant, not a live JEDEC read.)
- Flash-layout ID matches exactly.
- Installed bootloader ABI equals the required ABI.
- Release channel equals the channel compiled into the device's board profile.
- Firmware version passes the explicit version policy.
- Both slot image sizes are non-zero and within the slot bounds.
- The currently running slot is known and the candidate is the inactive slot.

Any unknown, missing, malformed, or contradictory identity is a hard rejection. No wildcard board IDs, generic MCU families, best-effort fallbacks, or implicit compatibility are allowed in production releases.

The server may filter releases for convenience, but device-side validation is authoritative.

## 5. Application image descriptor and bootloader checks

Each relocated slot image carries a **128-byte** fixed-layout image descriptor at offset 24 (immediately after the 24-byte ESP32 image header) and before loadable segments. Loadable segments therefore begin at offset 152. All integers are little-endian.

| Offset | Width | Field |
|---:|---:|---|
| 0 | 8 | Magic: ASCII LUNARIMG |
| 8 | 2 | Image descriptor schema: 1 |
| 10 | 2 | Descriptor length: 128 |
| 12 | 4 | Firmware version |
| 16 | 2 | Hardware revision minimum |
| 18 | 2 | Hardware revision maximum |
| 20 | 2 | Required bootloader ABI |
| 22 | 1 | MCU family enum |
| 23 | 2 | MCU variant enum |
| 25 | 2 | MCU silicon revision minimum |
| 27 | 2 | MCU silicon revision maximum |
| 29 | 1 | Release channel (1 stable, 2 development) |
| 30 | 24 | Product ID |
| 54 | 32 | Board ID |
| 86 | 24 | Flash-layout ID |
| 110 | 4 | Minimum flash bytes |
| 114 | 4 | Final slot image size in bytes |
| 118 | 4 | CRC-32/IEEE over bytes 0..117 |
| 122 | 6 | Reserved; all zero |

Identifier encoding and validation rules are identical to the OTA v2 descriptor. The image descriptor's slot-size field must equal the actual image length for that slot. Its firmware version and target identity must match the signed release descriptor.

The release tool inserts this descriptor into both slot-specific images and calculates the final image digest after relocation and descriptor insertion. The signed OTA release descriptor contains those final digests.

Before loading any image, the bootloader validates the image descriptor, exact board/product/MCU identity, hardware revision policy, flash capacity, layout ID, ABI, image bounds, descriptor checksum, ESP32 image structure, segment ranges, and image checksum. It must reject the candidate and try the other slot without executing any candidate segment if any check fails.

The bootloader must validate the descriptor before copying any image segment into RAM. It must not rely on application-side validation having occurred.

The descriptor checksum detects accidental corruption; it is not a cryptographic authenticity mechanism. Secure boot is a separate production requirement.

## 6. Flash layout and boot state

The current A/B map is retained for the first OTA v2 implementation. Its offsets, sector size, slot size, and esptool flash-size setting live in the canonical `firmware-profile.json` and are generated into the application, bootloader, and USB flashing environment:

| Offset | Region |
|---:|---|
| `0x1000` | second-stage bootloader |
| `0x8000` | redundant boot-state sectors |
| `0xA000` | device configuration |
| `0x11000` | slot A |
| `0x201000` | slot B |
| Slot size | `0x1E0000` bytes each |

The `flash_layout_id` is an immutable identifier for the complete map, not just a label. Any change to sector size, bootloader/state/config offsets, slot offsets, or slot size must use a new layout ID. Never reuse an ID for different physical offsets.

The boot-state format is versioned independently from the OTA descriptor and bootloader ABI. Each 32-byte record is little-endian:

| Offset | Width | Field |
|---:|---:|---|
| 0 | 4 | Magic `LST2` |
| 4 | 2 | State format version (2) |
| 6 | 2 | Record length (32) |
| 8 | 4 | Monotonic sequence |
| 12 | 1 | Active slot (0=A, 1=B) |
| 13 | 1 | State (0=confirmed, 1=pending, 2=trying) |
| 14 | 2 | Reserved; zero |
| 16 | 4 | Pending firmware version |
| 20 | 4 | Rejected firmware version |
| 24 | 4 | Reserved; zero |
| 28 | 4 | CRC-32/IEEE over bytes 0..27 |

Unknown state versions, invalid state values, zero pending versions in pending/trying states, non-zero reserved bytes, and CRC failures are treated as invalid records. Redundant-sector updates preserve one valid record across power loss.

The new boot-state format is not required to decode old prototype records. USB reinstallation initializes the new state.

## 7. Update transaction

The OTA application follows this order:

1. Determine the running slot and actual device identity.
2. Fetch one bounded metadata object.
3. Validate envelope, descriptor structure, signature, channel, version, and complete hardware compatibility.
4. Confirm any previously successful pending image according to the defined state machine.
5. Select only the inactive slot.
6. Open the versioned image asset and read its fixed 152-byte ESP32 header plus image descriptor prefix.
7. Validate the prefix and match its complete compatibility identity, version, ABI, layout, channel, and slot size against the signed release descriptor.
8. Only after those checks, erase the inactive slot, bounded by the signed image size and slot capacity.
9. Write the validated prefix, then download and write the exact remaining signed image length in bounded chunks; reject truncation and unexpected trailing bytes.
10. Read the image back from flash and compute SHA-256.
11. Compare the digest with the signed descriptor, then validate the complete ESP32 segment structure, entry point, checksum, and appended image hash.
12. Atomically write the pending boot state.
13. Restart.
14. Bootloader independently validates the candidate and expected pending version before loading it.
15. Candidate firmware must confirm within the defined timeout; otherwise bootloader rolls back.

No signature, hardware-compatibility, image-descriptor, or signed-size rejection may occur after the inactive slot has begun erasing. Full segment, entry-point, checksum, and appended-hash validation necessarily follows writeback; any failure leaves the active slot unchanged and does not commit a pending boot state.

## 8. Release channel and relay

- `stable` devices receive only stable artifacts produced by the protected `main` release workflow.
- `development` devices receive only development artifacts from a separate development feed.
- The channel is compiled into the device's board profile and is not changed by a manifest or customer Wi-Fi configuration.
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
- Wrong product, board revision, MCU family, MCU variant, MCU silicon revision, flash size, layout, ABI, channel, and version rejection.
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
