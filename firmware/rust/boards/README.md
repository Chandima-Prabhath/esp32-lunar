# Board profiles

Profiles describe confirmed hardware facts and are separate from chip-family selection. Keep product logic independent of board wiring. The Rust `platform::board` adapter owns compile-time CPU-clock, console-routing and configuration-partition decisions.

- `profiles/esp32-prototype.toml`: current classic ESP32 development hardware with 4 MiB flash. Verify every hardware fact against the actual module and board before manufacturing approval.
- `profiles/esp32s3-emulator.toml`: compile/emulator target only. No physical S3 board has been selected; flash size, PSRAM, crystal and pin mappings are intentionally unspecified. It is not an approved physical profile.
- `partitions/esp32-4mb.csv`: prototype partition layout, including factory and OTA application slots, OTA selection data, calibration and Moon Lamp configuration storage.

The CI bootloader package enables ESP-IDF application rollback. OTA slots alone do not implement a complete updater: network transport, trusted time, certificate policy, persistent anti-rollback state and end-to-end OTA activation remain unfinished.

Do not infer GPIO assignments from a chip family. GPIO routing belongs to a specific board/module profile and must be confirmed from its schematic.
