# Board profiles

Profiles describe confirmed hardware facts and are not substitutes for chip selection. Keep product logic independent of profile data. The Rust `platform::board` adapter is the compile-time implementation of each profile's CPU-clock, console-routing and configuration-partition decisions.

The classic ESP32 profile uses `partitions/esp32-4mb.csv`. It keeps NVS, OTA selection metadata, PHY calibration, three application slots (factory plus two future OTA slots), and the Moon Lamp configuration partition in separate non-overlapping regions. The current bootloader still boots the factory image; defining OTA slots does **not** enable OTA or rollback. Those require a separately built and validated OTA-capable bootloader before OTA can be implemented.

- `esp32-prototype.toml`: current classic ESP32 development hardware. Its silicon revision, 4 MiB flash and 40 MHz crystal have been confirmed.
- `esp32s3-emulator.toml`: compile/emulator target only. No physical S3 board has been selected, so flash size, PSRAM, crystal and pin mappings are intentionally unspecified. Its compile-time config offset exists only so the shared boot smoke test can read emulator flash; it is not a physical S3 storage profile.

Do not infer GPIO assignments from a chip family. GPIO routing belongs to a specific board/module profile and must be confirmed from its schematic.
