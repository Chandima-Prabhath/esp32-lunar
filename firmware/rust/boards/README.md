# Board profiles and partition layouts

Board profiles separate confirmed board/module facts from chip-family selection.
Keep product logic independent of board wiring. The Rust `platform::board`
adapter owns compile-time CPU-clock, console-routing and configuration-partition
decisions.

## Profiles

- `profiles/esp32-prototype.toml` is the current classic ESP32 development
  profile: ESP32-D0WD-V3 package/revision mapping, 4 MiB flash and a 40 MHz
  crystal expectation. The physical prototype has been identified and tested,
  but the profile's hardware revision is deliberately unverified
  (`hardware_revision_verified = false`). This is not a manufacturing-approved
  profile.
- `profiles/esp32s3-emulator.toml` is compile/emulator-only. There is no
  selected physical ESP32-S3 board. Its 4 MiB flash and 40 MHz crystal fields
  are synthetic build/emulator placeholders, not claims about a future module.
  PSRAM, physical flash, crystal and pin routing must be established from the
  selected hardware before a physical S3 profile is created.

## Partition layouts

- `partitions/esp32-4mb.csv` is the active prototype layout for 4 MiB flash:
  `legacy_cfg` at 0x9000 (24 KiB, migration source), `otadata` at 0xF000,
  `phy_init` at 0x11000, a 1.125 MiB `factory` app at 0x20000, two 1.125 MiB
  OTA app slots at 0x140000 and 0x260000, `lunar_cfg` at 0x380000 (64 KiB),
  and `nvs` at 0x390000 (64 KiB). The legacy region is retained for
  read-only configuration migration; new settings use the dedicated storage
  partitions.
- `partitions/esp32-4mb-antirollback-candidate.csv` is an unselected production
  candidate. It has no factory/test app partition and allocates two larger
  1.6875 MiB OTA slots. It changes the NVS/legacy region arrangement and is
  intended for evaluation with ESP-IDF application eFuse anti-rollback. It is
  not selected by the current prototype profile or flashing package. Do not
  flash it to hardware or burn eFuses as part of development work.

## Qualification boundaries

The CI bootloader package enables ESP-IDF application rollback. CI also tests
the prototype layout and candidate rollback behavior in software/emulator
models; these checks do not approve a physical partition migration or eFuse
provisioning. The candidate layout must undergo first-boot selection,
bootloader-compatibility, data-migration and recovery validation before
adoption.

Do not infer GPIO assignments from a chip family. GPIO routing belongs to a
specific board/module profile and must be confirmed from its schematic.
