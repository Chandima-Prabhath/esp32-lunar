# Hardware Profile Model

**Status:** Initial candidate profiles  
**Working branch:** `dev`

## Purpose

Keep silicon capabilities separate from the physical development board and
from individual device observations. This prevents a generic 30-pin board
from being mistaken for a specific PCB design, and lets multiple boards reuse
the same MCU profile.

## Profile layers

### 1. MCU profile — `mcu/`

Describes properties intrinsic to the silicon:

- MCU family, exact detected variant and silicon revision.
- Package identifier and CPU capabilities.
- Integrated radios and silicon features.

It must not contain external SPI flash capacity, crystal frequency, GPIO
wiring, USB-UART bridge, regulator details, onboard LED mapping, or per-unit
eFuse/security state.

### 2. Board profile — `boards/`

Describes the physical module/development board or production PCB:

- Board family, vendor/model and PCB revision (unknown until verified).
- Reference to the MCU profile.
- External flash identification/capacity and module clock.
- GPIO/peripheral mapping and electrical limits, only when verified.
- MCU platform backend, TinyGo target, bootloader ABI and flash-layout contract.

A board profile may remain a candidate while some details are unknown. Unknown
pin mappings must not be filled with assumptions based solely on a 30-pin
connector layout.

### 3. Device discovery report — generated, not committed as a reusable profile

Contains observations from one physical unit:

- esptool version, command/method and timestamp.
- Chip detection, flash ID and capacity.
- eFuse/security observations.
- Optional unit identity such as MAC address.

Reports containing MAC addresses or other per-device identifiers must stay
out of the reusable board profile and must not be committed publicly. Store
them locally or in an appropriately access-controlled manufacturing system.
Never write eFuses during discovery.

## Firmware profile schema\n\nThe canonical JSON firmware profile uses schema version 2 and includes an explicit `platform` field (`esp32` or `esp32s3`). This is separate from the silicon family/variant identity: the platform selects the startup, ROM, memory-map, flash and emulator implementation, while MCU identity describes the chip. Build and flash scripts must reject a platform whose backend is not implemented.\n\n## Current prototype

- MCU candidate: `mcu/esp32-d0wd-v3.yaml`.
- Board candidate: `boards/generic-esp32-devkit-30pin/board.yaml`.
- The board is described only as a generic 30-pin ESP32 development board;
  vendor, exact model, PCB revision and pin map remain unknown.
- Flash capacity is confirmed as 4 MiB by a successful esptool 5.5.0
  `flash-id` using `--no-stub`.
- Flash manufacturer/device identifiers are recorded as reported
  (`0x68` / `0x4016`); no commercial part number is inferred.
- Crystal is provisionally recorded as 40 MHz because the successful no-stub
  ROM connection reported 40 MHz. Earlier stub output disagreed, so physical
  confirmation remains open.
- The current TinyGo target and A/B flash layout are recorded as the existing
  firmware build contract, not as proof of the PCB's exact model.

The eFuse state observed on the development unit is deliberately excluded
from both reusable profiles. It is a per-device security observation, not a
board capability or production policy.

## Approval rules

1. Discovery creates evidence and candidate profiles; it never silently
   approves a new board.
2. MCU identity must match the selected MCU profile.
3. Flash size/layout must be validated against the firmware image before any
   erase operation.
4. GPIO and electrical properties require a schematic, datasheet, continuity
   measurement, or a controlled hardware test.
5. Unknown or contradictory identity means OTA is disabled.
6. Production boards receive their own board IDs even when they reuse the
   same MCU profile.

## Discovery automation

The host-side Go command in `tools/board` invokes esptool's ROM flash-ID path
(`--no-stub`), parses a strict allow-list of fields, and writes a JSON report.
It does not persist raw terminal output because the connection banner includes
the factory MAC address. It does not read flash contents or write flash/eFuses.

The `validate` subcommand rejects incomplete or incompatible reports. The
`import` subcommand generates candidate YAML files in a separate output
directory and refuses to overwrite them; human review is required before
profiles are used.

The crystal frequency printed by esptool is an estimate derived from UART
timing, not a direct measurement of the physical crystal. The importer records
it under `observations.esptool.crystal_frequency_estimate_mhz`; it must never
silently populate `module.crystal_frequency_mhz`. Physical module markings or
a verified schematic remain the authority for board clock configuration.

Generated MCU candidates are identity-only. They are not replacements for
existing MCU profiles that contain verified capabilities or limitations.

## Second development target\n\n- Candidate MCU: `mcu/esp32-s3r8.yaml`.\n- Candidate board: `boards/esp32-s3-devkitc-1-n16r8/board.yaml`.\n- Published configuration: 16 MiB flash and 8 MiB octal PSRAM.\n- Pinned TinyGo target: `esp32s3-n16r8-devkit`.\n- Runtime chip identity, revision, flash ID, PSRAM bring-up, crystal and electrical details remain pending physical discovery.\n\n## Future layout

```text
mcu/
  esp32-d0wd-v3.yaml
boards/
  generic-esp32-devkit-30pin/
    board.yaml
  moonlamp-<production-board-id>/
    board.yaml
docs/
  HARDWARE_PROFILES.md
```

Do not add speculative MCU families or production board definitions before
the hardware is selected and verified.
