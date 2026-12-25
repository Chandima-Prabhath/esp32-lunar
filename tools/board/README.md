# Board discovery tool

The board tool is a host-side Go utility. It invokes the installed esptool CLI
and records only parsed hardware properties. It does not read flash contents,
explicitly request a MAC address, write flash, or modify eFuses.

## Requirements

- Go 1.25 or newer.
- Espressif esptool 5.x available on PATH.
- A USB data cable and the device's serial port.

## Discover

Use the ROM bootloader flash-ID command to avoid the temporary stub flasher:

```sh
go run ./tools/board discover --port /dev/ttyUSB0 --out build/discovery/esp32.json
```

The report includes chip variant/revision, esptool's estimated crystal
frequency (when reported), flash manufacturer/device IDs, capacity, voltage
(when reported), esptool version, method and timestamp. The crystal value is
an observation inferred by esptool from UART timing; it is not a direct
measurement of the physical crystal and must not be used by itself to set
board clock configuration. The tool deliberately does not persist raw
terminal output because the esptool connection banner includes the factory
MAC address. A failed or partial flash identification produces no report.

Discovery is read-only. Do not add erase, write-flash, write-mem, or eFuse
write operations to this command.

## Validate

```sh
go run ./tools/board validate --report build/discovery/esp32.json
go run ./tools/board validate --report build/discovery/esp32.json \
  --expected-chip ESP32-D0WD-V3 --min-flash-bytes 4194304
```

Validation is fail-closed: malformed, unknown-schema, incomplete, or
incompatible reports are rejected.

## Import candidate profiles

```sh
go run ./tools/board import \
  --report build/discovery/esp32.json \
  --board-id generic-esp32-devkit-30pin \
  --board-family generic-esp32-devkit \
  --connector-pins 30 \
  --tinygo-target esp32-coreboard-v2 \
  --flash-layout-id lunar-esp32-ab-v1 \
  --bootloader-abi 1
```

This writes candidate MCU and board YAML files beneath
`build/board-import/`. It refuses to overwrite existing files. Review the
generated files before using them. The crystal estimate is written under
`observations.esptool`, never as `module.crystal_frequency_mhz`. The generated
MCU file is identity-only and is not a replacement for a richer existing MCU
profile. Do not copy generated files over active profiles without reconciling
their existing capabilities and firmware contracts. It never edits the active
profile or approves a profile automatically.

## Generate shared firmware identities

The canonical OTA identity is stored in
`boards/<board-id>/firmware-profile.json`. Generate both the TinyGo
application constants and the bootloader C header from that single file:

```sh
go run ./tools/board generate \
  --profile boards/generic-esp32-devkit-30pin/firmware-profile.json
```

This writes `ota/board_profile_esp32.go`, `bootloader/board_profile.h`,
and `boards/<board-id>/flash-layout.env`. CI regenerates all three into
temporary files and compares them with the committed outputs. Do not hand-edit generated files.
A stable profile must be marked `verified`, identify one exact non-generic
PCB revision, and set `release_channel` to `stable`.

## Limitations

- esptool CLI text is parsed using strict, fixture-tested patterns. Keep
  esptool pinned in development/CI and add fixtures when upgrading versions.
- Crystal frequency is an estimate reported by esptool from UART timing, not
  a direct measurement or proof of the crystal marking or board schematic.
  It is recorded as an observation, not module configuration.
- Flash IDs/capacity identify the attached flash device, not the board vendor.
- GPIO wiring, LED polarity, USB-UART bridge, regulator and electrical limits
  require separate board-level verification.
- eFuse security state is intentionally not part of reusable MCU/board
  profiles. A future per-device security probe must parse only allow-listed
  fields and must never persist key-block contents or factory MAC addresses.
