# Multi-MCU Repository Audit

**Status:** Initial source audit  
**Working branch:** `dev`  
**Audited target:** current classic ESP32 implementation  
**Purpose:** Identify concrete architecture coupling before introducing ESP32-S3.

This is a source-level audit of the current `dev` branch. It distinguishes observed implementation facts from proposed remediation. It is not a claim that the ESP32-S3 backend has been implemented or validated.

## 1. Executive finding

The repository has started separating MCU identity from board identity, but the implementation is still a single classic-ESP32 target pipeline. The existing profile generator emits shared ESP32-named outputs, the profile validator accepts only one MCU family/variant, the bootloader directly calls classic ESP32 ROM functions and registers, the application flash backend does the same, and CI/emulation build only `--chip esp32`.

**Changing only `firmware-profile.json` cannot produce a valid ESP32-S3 firmware or bootloader.** The next work must introduce explicit platform selection and separate platform backends before an S3 profile can be treated as buildable.

## 2. Findings by subsystem

### 2.1 Board and MCU profiles

**Files:** `mcu/esp32-d0wd-v3.yaml`, `boards/generic-esp32-devkit-30pin/board.yaml`, `boards/generic-esp32-devkit-30pin/firmware-profile.json`, `internal/boardprofile/profile.go`

Observed:
- The YAML documentation correctly separates silicon properties, board/module properties, and per-device observations.
- The JSON firmware profile combines board identity, MCU family/variant IDs, silicon revision range, flash geometry, bootloader ABI, release channel, and TinyGo target.
- The current validator explicitly requires `mcu_family == "esp32"`, family ID 1, variant `esp32-d0wd-v3`, and variant ID 1.
- The profile has no independent `platform` or `bootloader_backend` field.
- The profile validator contains classic-ESP32-era layout assumptions, including a fixed bootloader offset and 64 KiB slot alignment rule.
- The profile supports a 16 MB flash-size string in its size map, but that does not make its bootloader, OTA backend, or emulator support 16 MB.
- Generated Go and C outputs contain MCU identity and flash constants, but the output is fixed to `ota/board_profile_esp32.go` and `bootloader/board_profile.h`.

Impact:
- The schema cannot currently express an ESP32-S3 platform independently from its silicon identity.
- A profile could not safely choose a different startup/linker/ROM implementation.
- A single generated Go/C output path risks target cross-contamination when building multiple profiles in sequence.

Required change:
- Add a platform identifier separate from MCU family/variant.
- Define MCU profile references and validate family/variant/platform combinations.
- Make generated output paths target-specific and deterministic.
- Move architecture-specific layout constraints into the relevant platform/layout validator rather than applying classic ESP32 assumptions globally.

### 2.2 Bootloader core and platform coupling

**Files:** `bootloader/boot.c`, `bootloader/layout.h`, `bootloader/start.S`, `bootloader/boot.ld`, `bootloader/build.sh`

Observed:
- `boot.c` hard-codes classic ESP32 ROM flash read/write/erase addresses and ROM UART functions.
- It reads classic ESP32 eFuse/system registers for silicon revision and package ID.
- It disables watchdogs using classic ESP32 register addresses.
- It writes a classic ESP32 ROM flash-chip-size global at `0x3ffae274`.
- Segment allow-lists are hard-coded to classic ESP32 IRAM/DRAM address windows.
- The bootloader assumes the classic ESP32 image header/segment semantics and a classic ESP32 ROM handoff.
- `start.S` uses Xtensa windowed-register startup instructions and calls `boot_main` using the classic Xtensa ABI.
- `boot.ld` places code/data in classic ESP32 address ranges and imports classic ESP32 ROM `memcpy`/`memset` addresses.
- `build.sh` defaults to `xtensa-esp32-elf-gcc` and `esptool --chip esp32 elf2image`.

Impact:
- This bootloader cannot be retargeted to ESP32-S3 by changing generated constants. Even though both MCUs use Xtensa-family cores, their ROM interfaces, register maps, memory layout, and startup/linker requirements must be treated as separate platform contracts.
- The bootloader is currently one combined file, so shared policy and hardware operations are difficult to test independently.

Required change:
- Extract pure/common boot-state and image-policy code from hardware operations.
- Define a small platform interface for flash operations, identity detection, watchdog setup, memory validation, logging and image handoff.
- Keep separate startup assembly, linker script, ROM bindings, and memory maps for classic ESP32 and ESP32-S3.
- Validate segment ranges against platform-specific memory maps rather than a shared hard-coded address allow-list.

### 2.3 Application flash and device identity

**Files:** `ota/flash_esp32.go`, `ota/device_identity_esp32.go`

Observed:
- The flash backend has the `esp32` build constraint and uses fixed classic ESP32 ROM function addresses.
- It disables/restores cache and interrupts using classic ESP32 ROM/register interfaces.
- It hard-codes the flash chip size as 4 MiB at `0x3ffae274`.
- The runtime identity reader decodes classic ESP32 eFuse fields for package ID and revision.
- `flashEnd` is a compile-time 4 MiB constant even though the board profile carries a capacity field.
- The device identity reports profile flash capacity rather than probing JEDEC flash at runtime.
- The current generated identity file and implementation are named specifically for ESP32.

Impact:
- A 16 MiB S3 profile would still be constrained by classic ESP32 flash routines and the 4 MiB bound.
- Reusing this backend on S3 would risk incorrect register access, cache handling, identity detection, and flash writes.
- The `esp32` build tag is not sufficient evidence that a file is valid on every chip in the ESP32 product family.

Required change:
- Introduce platform-specific flash and identity backends selected explicitly by the build.
- Derive flash bounds from validated board-profile values and independently enforce physical flash bounds where the platform supports safe detection.
- Keep shared OTA code unaware of ROM addresses, cache registers, and eFuse layouts.
- Add compile-time/build-matrix checks that prevent multiple or missing platform implementations.

### 2.4 Profile generation and build scripts

**Files:** `tools/board/generate.go`, `internal/boardprofile/profile.go`, `build.sh`, `flash-esp32.sh`, `bootloader/build.sh`

Observed:
- The generator writes one Go identity file, one C header, and one shell layout file.
- The Go output defaults to an ESP32-specific filename; the C header is consumed by the current bootloader.
- The shell layout includes the TinyGo target and flash offsets but no explicit MCU platform/toolchain selection.
- `build.sh` builds only the TinyGo application selected by `TINYGO_TARGET`.
- `flash-esp32.sh` is explicitly classic-ESP32-oriented and invokes the one current bootloader build.
- `bootloader/build.sh` is tied to classic ESP32 GCC and esptool chip selection.

Impact:
- The scripts do not yet model a platform-specific bootloader compiler, linker, chip selection, emulator, or source set.
- Repeated builds for different targets could overwrite shared generated files and binaries.

Required change:
- Introduce a single explicit selected-profile build context.
- Have the profile resolve platform toolchain, compiler, linker script, esptool chip name, emulator chip, and target-specific source sets.
- Use per-target build directories/artifacts; never let concurrent or sequential matrix builds share generated target files.
- Keep USB flashing scripts explicit about the selected board and reject mismatched artifact/profile identity before opening the serial port.

### 2.5 OTA compatibility and release tooling

**Files:** `docs/HARDWARE_COMPATIBILITY.md`, `ota/device_identity_esp32.go`, `internal/boardprofile/profile.go`, `tools/ota/`

Observed:
- The OTA v2 descriptor already has MCU family and MCU variant fields and signs target identity, flash layout, ABI, channel, image sizes, and hashes.
- The current documented enum assigns only family 1 to ESP32 and variant 1 to ESP32-D0WD-V3.
- Device-side compatibility is intended to reject unknown family/variant values.
- The bootloader independently validates image identity, but its actual hardware identity detector is classic ESP32-specific.
- The current profile validator rejects any MCU other than the classic ESP32 variant.

Impact:
- The wire format has fields capable of representing additional IDs, but implementation and enum policy do not yet support S3.
- Adding S3 must not weaken exact board/MCU matching or rely only on server-side filtering.
- A new platform bootloader may require an ABI change; this must be decided before artifacts are generated.

Required change:
- Assign stable, documented S3 family/variant identifiers after confirming the exact silicon identity.
- Add positive and negative tests for both targets, including cross-target metadata/image rejection.
- Keep OTA descriptor schema, bootloader ABI, and flash-layout ID as separate versioned contracts.
- Change only the contract that actually changes; do not bump layout ID if the physical map remains identical, and do not preserve an ABI number if the platform interface is incompatible.

### 2.6 Emulator and CI

**Files:** `tools/emulator/run-esp32.sh`, `tools/emulator/make_esp32_efuse.py`, `docs/ESP32_EMULATION.md`, `.github/workflows/firmware.yml`

Observed:
- The emulator script generates an ESP32-specific eFuse fixture.
- It invokes `esptool --chip esp32 merge-bin` and `esp-emu --chip esp32`.
- The documentation describes the original ESP32 revision-3 model and a 4 MiB flash image.
- CI builds one classic ESP32 bootloader with `xtensa-esp32-elf-gcc`.
- CI runs one classic ESP32 TinyGo target and one classic ESP32 emulator test.
- Current CI does not test cross-MCU compatibility, A/B rollback on two platforms, or a second boot path.

Impact:
- The existing emulator success proves the current ESP32 boot path only.
- S3 requires its own ROM/emulator support, fixture, flash image and validation path.
- An S3 build must not be allowed to pass by accidentally invoking the ESP32 emulator.

Required change:
- Verify the pinned emulator version's actual ESP32-S3 support and exact CLI/options before implementing the S3 runner.
- Create separate target-specific fixture generation and runner logic.
- Add CI matrix entries that assert the selected chip/platform and expected application identity.
- Add boot-state, rollback, malformed-image and cross-target rejection tests for both.

## 3. Dependency and risk map

| Area | Current state | S3 blocker | Risk if reused unchanged |
|---|---|---|---|
| Profile validator | ESP32-D0WD-V3 only | Platform + MCU schema | Wrong target accepted/rejected |
| Generator | Fixed ESP32 outputs | Target-aware outputs | Cross-build contamination |
| Bootloader ROM calls | Classic ESP32 addresses | S3 ROM backend | Invalid calls / crash |
| Startup + linker | Classic ESP32 Xtensa layout | S3 startup/memory map | Cannot boot |
| Segment validation | Classic ESP32 RAM windows | Platform memory map | Reject valid or accept unsafe segments |
| OTA flash | Classic ESP32 ROM/cache + 4 MiB | S3 flash backend and capacity | Flash corruption / bounds errors |
| MCU identity | Classic ESP32 eFuse fields | S3 identity decoder | Wrong target identity |
| USB build/flash | Classic ESP32 only | Explicit S3 toolchain/chip | Wrong artifact flashed |
| Emulator | ESP32 only | S3 ROM/emulator path | False confidence |
| CI | Single target | Build/test matrix | Regressions hidden |

## 4. Implementation order

1. Freeze this audit and architecture boundary before refactoring.
2. Add schema and generator support for explicit platform selection while preserving the current profile's generated outputs.
3. Add the S3 board candidate profile and validate only facts supported by official board specifications; keep discovery-dependent fields pending.
4. Split build artifacts and toolchain selection by target.
5. Extract common bootloader policy into host-testable code without changing current ESP32 behavior.
6. Move classic ESP32 hardware-specific code into an explicit platform backend and keep its emulator/physical regression green.
7. Implement the S3 platform backend from official Espressif technical references and validate it with the actual pinned compiler/emulator.
8. Add dual-target OTA rejection and rollback tests.
9. Physically validate the S3 board when available.

## 5. Guardrails

- Do not edit the working classic ESP32 bootloader and OTA backend in a single unreviewable rewrite.
- Do not create an S3 profile that claims to be verified before physical discovery.
- Do not assume S3 has identical flash layout, ROM API, memory map, PSRAM configuration, or cache behavior.
- Do not use classic ESP32 register addresses or ROM entry points on S3.
- Do not write flash or eFuses during profile discovery.
- Do not enable stable release publishing as part of multi-MCU work.
- Do not flash hardware or deploy from CI.
- Every platform change must have host tests and an emulator boot test before physical testing.

## 6. Audit limitations

This audit is based on source files on the `dev` branch at the time of writing. It does not certify external toolchain or emulator support for ESP32-S3, and it does not replace an authoritative review of Espressif's S3 technical reference manual, ROM API, boot process, or the exact pinned TinyGo target implementation. Those are explicit research tasks in the next milestone.
