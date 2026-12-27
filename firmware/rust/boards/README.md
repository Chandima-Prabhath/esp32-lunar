# Board profiles

Profiles describe confirmed hardware facts and are separate from chip-family selection. Keep product logic independent of board wiring. The Rust `platform::board` adapter owns compile-time CPU-clock, console-routing and configuration-partition decisions.

- `profiles/esp32-prototype.toml`: current classic ESP32 development hardware with 4 MiB flash. Verify every hardware fact against the actual module and board before manufacturing approval.
- `profiles/esp32s3-emulator.toml`: compile/emulator target only. No physical S3 board has been selected; flash size, PSRAM, crystal and pin mappings are intentionally unspecified. It is not an approved physical profile.
- `partitions/esp32-4mb.csv`: development/emulator layout with factory plus two OTA slots. The old raw configuration address is explicitly contained in `legacy_cfg` (read-only migration); a separate `nvs` partition is reserved after `lunar_cfg`. It is not suitable for ESP-IDF application eFuse anti-rollback.
- `partitions/esp32-4mb-antirollback-candidate.csv`: candidate production layout with two larger OTA slots and no factory/test app partition. It is not yet selected by the firmware profile or flashing package; first-boot selection and bootloader compatibility must be validated before adoption.

The CI bootloader package enables ESP-IDF application rollback. OTA authenticity is based on our Ed25519 release signature. The candidate production layout is being evaluated for hardware eFuse anti-rollback; do not burn eFuses or flash it to hardware as part of development CI.

Do not infer GPIO assignments from a chip family. GPIO routing belongs to a specific board/module profile and must be confirmed from its schematic.
