# Board profiles

Profiles describe confirmed hardware facts and are not substitutes for chip selection. Keep product logic independent of profile data. The Rust `platform::board` adapter is the compile-time implementation of each profile's CPU-clock and console-routing decisions.

- `esp32-prototype.toml`: current classic ESP32 development hardware. Its silicon revision, 4 MiB flash and 40 MHz crystal have been confirmed.
- `esp32s3-emulator.toml`: compile/emulator target only. No physical S3 board has been selected, so flash size, PSRAM, crystal and pin mappings are intentionally unspecified.

Do not infer GPIO assignments from a chip family. GPIO routing belongs to a specific board/module profile and must be confirmed from its schematic.
