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


## 7. Pinned toolchain and emulator research (2026-12-25)

The following details were verified against the exact pinned versions and official project sources:

### TinyGo v0.45.0

- The exact board target exists as `targets/esp32s3-n16r8-devkit.json`.
- It inherits `esp32s3`, adds build tags `esp32s3_n16r8_devkit` and `machine.psram`, and sets `__psram_size=8M`.
- The underlying `esp32s3` target uses the `esp32s3` and `esp` build tags, an S3-specific linker script, S3 startup/interrupt assembly, and the `esp32s3` binary format.
- The board mapping file is `src/machine/board_esp32s3-n16r8-devkit.go`, guarded by `esp32s3_n16r8_devkit`. It documents the ESP32-S3-WROOM-1-N16R8 pin mapping and identifies GPIO35-37 as connected to octal PSRAM.
- The S3 target's build tags do **not** include the classic `esp32` tag.

Sources:
- [TinyGo v0.45.0 S3 N16R8 target](https://github.com/tinygo-org/tinygo/blob/v0.45.0/targets/esp32s3-n16r8-devkit.json)
- [TinyGo v0.45.0 ESP32-S3 base target](https://github.com/tinygo-org/tinygo/blob/v0.45.0/targets/esp32s3.json)
- [TinyGo v0.45.0 board mapping](https://github.com/tinygo-org/tinygo/blob/v0.45.0/src/machine/board_esp32s3-n16r8-devkit.go)
- [TinyGo v0.45.0 Octal PSRAM implementation](https://github.com/tinygo-org/tinygo/blob/v0.45.0/src/runtime/psram_esp32s3.go)

Repository impact:
- Current `ota/flash_esp32.go`, `ota/update.go`, and `portal/radio.go` are explicitly guarded by `//go:build esp32`. They will not be selected by the pinned S3 target.
- The application currently has no explicit shared `esp` abstraction that makes those three implementations automatically portable.
- The target already contains a board mapping, so the Moon Lamp board profile should select the official TinyGo target rather than inventing a custom pin map. Do not assume its onboard WS2812 LED is the Moon Lamp output.

### Espressif esp-emu v1.6.0

The exact pinned emulator release lists ESP32-S3 as supported. Its README states that it boots the real chip ROM and bootloader. The v1.6.0 getting-started guide lists `esp32s3` as a valid `--chip` and ESP32-S3 revision 0 as the bundled ROM revision.

- [esp-emu v1.6.0 README and supported-chip table](https://github.com/espressif/esp-emulator/blob/v1.6.0/README.md)
- [esp-emu v1.6.0 getting-started and CLI options](https://github.com/espressif/esp-emulator/blob/v1.6.0/docs/guides/GETTING-STARTED.md)

This supports a real ROM-to-application S3 emulation test. It does not prove that all peripherals or the exact N16R8 flash/PSRAM setup are already configured in our runner. Those must be tested explicitly.

### Official board specification

Espressif's current DevKitC-1 documentation lists the exact N16R8 ordering code with an ESP32-S3-WROOM-1 module, 16 MB flash, 8 MB PSRAM, and onboard PCB antenna.

- [Espressif ESP32-S3-DevKitC-1 v1.1 user guide](https://docs.espressif.com/projects/esp-dev-kits/en/latest/esp32s3/esp32-s3-devkitc-1/user_guide_v1.1.html)

These are published board specifications, not physical observations of the user's unit. Record the actual chip revision, JEDEC flash ID/capacity, PSRAM bring-up result, crystal and board revision only after physical discovery.

### Consequence for implementation

The S3 path is technically feasible with the pinned TinyGo and emulator versions. The next engineering work should therefore focus on:
1. making the profile/generator select the exact `esp32s3-n16r8-devkit` target and an explicit S3 platform;
2. separating files guarded by `esp32` from common code and S3-specific implementations;
3. extracting the classic bootloader backend without changing its behavior;
4. building the S3 bootloader backend and testing it with `esp-emu --chip esp32s3`.

No S3 bootloader or application backend is implemented by this research update.


## 8. Candidate S3 profile files added

The following candidate-only descriptions are now present on `dev`:

- `mcu/esp32-s3r8.yaml` — MCU-level candidate based on the ESP32-S3R8 module specification. Physical chip marking, eFuse revision and runtime identity remain pending.
- `boards/esp32-s3-devkitc-1-n16r8/board.yaml` — board-level candidate for the exact DevKitC-1 N16R8 ordering code. It records published 16 MB flash and 8 MB octal PSRAM as specification-derived values, not physical measurements, and selects the pinned TinyGo target `esp32s3-n16r8-devkit`.

No `firmware-profile.json` has been added for S3 yet. The current strict JSON profile validator and OTA descriptor validator accept only classic ESP32 / ESP32-D0WD-V3. Adding a fake or bypassed profile before those validators are deliberately generalized would create a misleading impression that S3 builds are supported. The next implementation change is to version the profile schema, introduce explicit platform selection, and generalize the OTA identity enum with tests while preserving the existing ESP32 generated output and release behavior.

The S3 profile remains `candidate`; the new YAML does not authorize flashing, OTA publishing, or stable release.


## 9. Implementation progress — platform/profile and OTA identity foundation

The following changes have since been committed to `dev`:

- Firmware profile schema is now version 2 and requires an explicit `platform` field. The current generic ESP32 profile declares `platform: esp32`.
- The profile validator maps platform, MCU family and exact variant as one strict tuple:
  - classic ESP32: family ID 1, variant ID 1 (`ESP32-D0WD-V3`);
  - ESP32-S3: family ID 2, variant ID 2 (candidate `ESP32-S3R8`).
- The flash-layout validator no longer hard-codes the classic ESP32 bootloader offset or the 64 KiB slot alignment rule. It retains sector alignment, ordering, non-overlap, capacity and slot-size bounds. Each future platform/layout still needs its own authoritative layout definition.
- Generated Go, C and shell identity outputs now carry the selected platform. The generator sends non-classic generated files to separate staging/platform paths rather than overwriting the working classic ESP32 artifacts.
- OTA v2 metadata and embedded image descriptor parsers recognize the S3 family/variant pair. Host tests cover S3 descriptor round-trip, image descriptor round-trip, exact S3 compatibility, and rejection in both directions between classic ESP32 and S3 identities. The OTA descriptor byte layout, envelope version, signature domain and image descriptor layout have not changed.
- The current release packager explicitly rejects non-classic platforms, preventing a classic ESP32 binary from being signed and labeled as S3.
- The classic ESP32 application identity backend returns an empty identity on a generated platform mismatch. The classic bootloader has a compile-time platform guard. The current build, bootloader and USB flash scripts fail closed for S3 rather than invoking classic ESP32 ROM/register code.

**This is groundwork, not S3 firmware support.** The S3 application flash/identity backend, bootloader startup/linker/ROM backend, S3 image relocation/validation, and S3 emulator runner are still absent. There is intentionally no S3 `firmware-profile.json` or OTA release feed yet. The S3 board remains candidate-only and cannot be built, packaged, flashed or OTA-updated by the current pipeline.

The next implementation phase is to split common boot-state/image policy from classic ESP32 hardware operations, while keeping the existing emulator and physical ESP32 regression green. Then the S3 backend can be implemented against its own memory map, ROM API and startup contract.


### Shared bootloader core extraction — first slice

The durable boot-state record has now been extracted into `bootloader/core/boot_state.h`. The record layout, CRC-32 validation, reserved-field checks, pending-version rule, and write preparation are platform-independent and no longer live inside the classic ESP32 bootloader implementation.

The existing classic bootloader now calls the shared validation and record-preparation functions. `bootloader/layout.h` checks at compile time that the generated board profile's state constants match the shared contract. A host C test suite covers valid confirmed/pending/trying records, sequence preparation, CRC corruption, invalid state fields and reserved bytes; CI compiles and runs it with warnings treated as errors.

This is deliberately a narrow extraction: ROM flash calls, eFuse detection, watchdog registers, RAM segment allow-lists, startup, linker layout and image handoff remain classic ESP32-specific. The next extraction should isolate image descriptor and boot policy from those hardware operations, keeping the existing emulator boot path as a regression gate.


### Bootloader platform boundary — first backend split

The boot coordinator has now moved to `bootloader/core/boot.c` and depends on the contract in `bootloader/core/platform.h`. The shared coordinator no longer contains ROM entry-point addresses, register addresses, eFuse decoding, watchdog register writes, or hard-coded RAM address windows.

The original classic ESP32 implementations now live in `bootloader/platform/esp32/platform.c`. That backend owns ROM flash read/write/erase, chip revision/package detection, watchdog setup, flash-size register configuration, segment/entry address allow-lists, RAM copying, UART logging/flush and final entry-point handoff. The bootloader build links the shared core with this explicit backend.

This split preserves a platform-specific implementation for the current board while making the core's hardware dependency explicit and replaceable. It does **not** yet make the bootloader portable by itself: the classic `start.S`, `boot.ld`, compiler and esptool invocation are still selected by the existing classic ESP32 build script. The next cleanup is to move startup/linker/build configuration under `platform/esp32`, then add an S3 implementation of the same platform contract.


## 10. ESP32-S3 ROM boot offset and TinyGo image-relocation research (2026-12-25)

The exact S3 boot flow has now been checked against Espressif's official ESP-IDF documentation, rather than inferred from the classic ESP32 layout.

### ROM bootloader offset is platform-specific

- ESP32-S3 ROM loads the second-stage bootloader image from flash offset `0x0`. This is explicitly stated in Espressif's [ESP32-S3 application startup flow](https://docs.espressif.com/projects/esp-idf/en/latest/esp32s3/api-guides/startup.html).
- Espressif's [ESP32-S3 partition-table documentation](https://docs.espressif.com/projects/esp-idf/en/stable/esp32s3/api-guides/partition-tables.html) also identifies the primary second-stage bootloader at offset `0x0`.
- The same S3 documentation gives the default partition-table offset as `0x8000` and the default factory application offset as `0x10000`. Those are ESP-IDF defaults, not an approved layout for this custom bootloader.
- The current classic ESP32 profile places its bootloader at `0x1000`. The S3 backend must therefore build and flash its bootloader at `0x0`; changing only the profile's generated offset would be insufficient because the current build script, linker script, compiler selection, esptool chip selection and emulator runner are classic-ESP32-specific.

The profile schema can represent a zero bootloader offset, but no S3 `firmware-profile.json` or final S3 flash geometry is being created yet. In particular, do not assume that the ESP-IDF default partition table should be inserted into this custom A/B layout.

### TinyGo v0.45.0 S3 OTA relocation requirements

The pinned S3 linker script and startup assembly expose additional relocation requirements beyond the classic ESP32 DROM pointer:

- The S3 linker places IROM and DROM in separate virtual windows but maps them through one shared 64 KiB MMU page table. The TinyGo image builder computes separate physical IROM and DROM offsets and patches `_irom_flash_addr` and `_drom_flash_addr` in a RAM-loaded segment.
- The S3 startup assembly also reads `__flash_data_phys`, `_flash_data_mmu_index` and `_flash_data_mmu_pages` to map the `machine.Flash` region. The linker derives `__flash_data_phys` from the linked DROM layout; it is embedded as a literal consumed by startup.
- The OTA descriptor insertion adds 128 bytes after the 24-byte ESP image header. Slot relocation also changes physical flash placement. The S3 packager must correctly account for both changes for IROM, DROM and the `machine.Flash` mapping, not just patch the two obvious address variables.
- The S3 target reserves the upper DROM cache window for PSRAM. The custom bootloader must validate and load only segments safe before application startup has initialized PSRAM. It must not blindly accept the full PSRAM address range as a bootloader-copy destination.

Pinned source references:
- [TinyGo v0.45.0 S3 linker script](https://github.com/tinygo-org/tinygo/blob/v0.45.0/targets/esp32s3.ld)
- [TinyGo v0.45.0 S3 startup assembly](https://github.com/tinygo-org/tinygo/blob/v0.45.0/src/device/esp/esp32s3.S)
- [TinyGo v0.45.0 ESP image builder](https://github.com/tinygo-org/tinygo/blob/v0.45.0/builder/esp.go)

### Implementation gate

Before enabling S3 release packaging, build a real minimal S3 ELF with the pinned TinyGo target and inspect the emitted ELF symbols and image segments. Then implement a dedicated S3 relocator with tests that verify both slot images, descriptor insertion, checksum/hash recalculation, IROM/DROM mappings, and the `machine.Flash` physical mapping. The S3 bootloader backend and emulator test must independently validate the resulting image. Until those checks pass, S3 release packaging remains explicitly disabled.


## 11. ESP32-S3 image placement and ROM flash backend constraints (2026-12-25)

Further source inspection of the pinned TinyGo v0.45.0 implementation and Espressif ESP-IDF v5.5 establishes additional constraints for the S3 implementation.

### 64 KiB slot alignment is a platform invariant

The S3 linker uses 64 KiB flash MMU pages, with IROM and DROM sharing the flash MMU table. TinyGo's builder computes the IROM and DROM physical offsets so their low 16 bits match the corresponding virtual addresses. Consequently, an OTA slot base must preserve that page relationship. The existing classic ESP32 slot offsets (which are only 4 KiB aligned) cannot be reused for S3. The S3 profile validator now rejects slot offsets or slot sizes that are not 64 KiB aligned. This is a layout constraint only; it does not define or approve a complete S3 flash map.

### Descriptor insertion changes the S3 layout

The OTA v2 descriptor is inserted at byte offset 24, shifting all following image content by 128 bytes. The S3 packager must therefore rebuild the physical placement of IROM and DROM after descriptor insertion, preserving each segment's virtual/physical 64 KiB page relationship. Merely adding the slot base to the classic DROM pointer is incorrect.

The S3 linker also derives `__flash_data_phys`, `_flash_data_mmu_index`, and `_flash_data_mmu_pages` for the `machine.Flash` mapping from DROM geometry and flash extent. The startup assembly consumes these values. The S3 relocator must recalculate or patch the relevant values consistently with the relocated DROM and slot base. A release image must be rejected if any required startup symbol is missing, outside a RAM-loaded segment, duplicated, or inconsistent with the computed layout.

### ROM flash operations and silicon identity

Espressif ESP-IDF v5.5's S3 ROM linker map exports the S3-specific flash operations and cache helpers. The ROM symbols are not the classic ESP32 addresses currently hard-coded in our backend. The S3 backend should use the S3 ROM map and the documented `esp_rom_spiflash.h` function signatures, including the 4-byte alignment requirements for read/write and sector-based erase semantics. Cache disable/restore must follow the S3 ROM contract; do not transplant classic ESP32 register writes or cache calls.

ESP-IDF's S3 eFuse definitions expose package version and wafer major/minor revision fields through S3-specific eFuse structures. The S3 identity backend must decode those documented fields and fail closed for unknown package/revision encodings. The classic ESP32 eFuse register offsets and bit positions are not reusable.

Pinned references:
- TinyGo [ESP32-S3 linker script](https://github.com/tinygo-org/tinygo/blob/v0.45.0/targets/esp32s3.ld)
- TinyGo [ESP32-S3 startup assembly](https://github.com/tinygo-org/tinygo/blob/v0.45.0/src/device/esp/esp32s3.S)
- TinyGo [ESP image builder](https://github.com/tinygo-org/tinygo/blob/v0.45.0/builder/esp.go)
- Espressif [ESP-IDF v5.5 S3 ROM linker map](https://github.com/espressif/esp-idf/blob/v5.5/components/esp_rom/esp32s3/ld/esp32s3.rom.ld)
- Espressif [ROM SPI flash API declarations](https://github.com/espressif/esp-idf/blob/v5.5/components/esp_rom/include/esp_rom_spiflash.h)
- Espressif [ESP32-S3 eFuse low-level definitions](https://github.com/espressif/esp-idf/blob/v5.5/components/hal/esp32s3/include/hal/efuse_ll.h)
- Espressif [ESP32-S3 eFuse register definitions](https://github.com/espressif/esp-idf/blob/v5.5/components/soc/esp32s3/register/soc/efuse_reg.h)

The S3 packager, bootloader, and emulator remain disabled. No S3 flash-layout profile has been approved, and no physical hardware has been tested.

## 12. CI fixture for the pinned ESP32-S3 TinyGo linker contract

CI now builds a minimal application with the exact TinyGo target
`esp32s3-n16r8-devkit` twice: once as an ELF for inspection and once as the
ESP image binary. The fixture references a read-only string from non-inlined
code so the linker must retain flash-backed data as well as executable code.

The inspection step checks that the ELF is Xtensa, contains load segments in
the ESP32-S3 IROM and DROM virtual windows, and exports exactly one instance
of each startup-layout symbol:

- `_irom_flash_addr`, `_drom_flash_addr`
- `_irom_mmu_pages`, `_drom_mmu_index`, `_drom_mmu_pages`
- `__flash_data_phys`, `_flash_data_mmu_index`, `_flash_data_mmu_pages`

CI retains both fixture outputs as a 14-day artifact. This is a compiler/linker
contract test only: it does not package an OTA release, validate a relocated
image, build the S3 bootloader, emulate S3 startup, or claim hardware support.
Those remain separate gates. The fixture is intentionally independent of the
candidate board's unverified flash geometry.


## 13. Inspecting the actual S3 ELF and binary (2026-12-25)

The first successful CI artifact from run #343 was downloaded and inspected with
the pinned TinyGo v0.45.0 toolchain. This is now based on the emitted ELF and
binary, not only on source inspection.

### Observed linker and image values

The fixture produced these relevant values:

| Item | Observed value |
|---|---:|
| RAM image size | `0x0F80` |
| IROM VMA / size | `0x42000F80` / `0x1658` |
| IROM physical image offset before descriptor insertion | `0x0F80` |
| DROM VMA / size | `0x3C0125E0` / `0x022C` |
| DROM physical image offset before descriptor insertion | `0x25E0` |
| IROM MMU pages | `1` |
| DROM MMU index / pages | `1` / `1` |
| `machine.Flash` physical start | `0x3000` |
| `machine.Flash` MMU index / pages | `2` / `64` |
| `machine.Flash` mapped extent | through physical offset `0x400000` |

The two patchable physical-address variables, `_irom_flash_addr` and
`_drom_flash_addr`, point into the ROM-loaded `.data` segment. The other
mapping values are absolute linker symbols consumed by an ordered eight-word
literal block in the ROM-loaded `.iram` segment. In this artifact that block
starts at `.iram+0x6C`; this offset is an observation, not a constant to bake
into a relocator.

The inspection tool now checks the ELF section bytes against the corresponding
RAM segments in the emitted ESP image, verifies that the IROM and DROM payloads
are at the offsets derived from the linker VMAs, validates the shared MMU index
and page-count relationships, and locates exactly one matching startup literal
block. CI should fail if the pinned compiler/linker contract changes.

### Descriptor insertion has a page-boundary consequence

For this fixture, the 128-byte OTA descriptor changes the RAM image size from
`0x0F80` to `0x1000`. Since the IROM VMA low 16 bits remain `0x0F80`, the
first valid IROM physical offset moves to `0x10F80`, not `0x0F80`. DROM
then moves to `0x225E0`. The relocated physical MMU page bases therefore
become the slot base plus `0x10000` for IROM and plus `0x20000` for DROM
for this fixture. This demonstrates why descriptor insertion requires
recomputing the full S3 image layout and its padding.

### `machine.Flash` needs a dedicated shared data region

TinyGo's S3 `machine.Flash` implementation is a writable block device:
reads use the memory-mapped `__flash_data_start/end` range, while writes and
erases use the physical `__flash_data_phys` offset. In the stock fixture,
that physical offset is only `0x3000`, relative to TinyGo's standalone image
base. It is not an OTA-slot-safe physical address.

The stock linker script also maps a 64-page (`4 MiB`) flash-data range even
when the candidate board's published module configuration has 16 MiB of flash.
That does not mean the whole 16 MiB is exposed as `machine.Flash`.

The S3 board layout must therefore reserve one explicit persistent data region
shared by both A/B slots. The S3 image build/relocation contract must map that
region without allowing `machine.Flash` writes or erases to touch either OTA
slot, the bootloader, boot state, or configuration sectors. Both slot images
must resolve to the same physical data region. The linker-provided virtual
start/end values, physical base, MMU page index and page count must remain
mutually consistent. No data-partition offset or final flash geometry is
approved by this audit.

This is still an inspection fixture, not an S3 OTA packager. The next
implementation step is to make the data-region geometry an explicit profile
contract and establish a reliable way to set all corresponding linker/startup
values before implementing the S3 relocator.


## 14. Fixture safety and linker-level flash partitioning

The fixture must retain the TinyGo `machine.Flash` implementation for
link-time inspection without executing flash operations. The ESP32-S3
`machine.Flash` methods in TinyGo v0.45.0 convert signed offsets to
`uintptr`/unsigned physical offsets before their bounds checks; negative
offsets are not a safe way to probe the API. The fixture therefore keeps a
function reference to the flash exercise routine but never invokes it.

The implementation path is a profile-specific TinyGo target and linker
script, generated from the pinned TinyGo v0.45.0 target/linker inputs. It must
set the persistent data partition's physical start and end and derive the
virtual bounds and MMU mapping from those same values at link time. The
relocator should only handle slot-dependent IROM/DROM physical addresses and
the image descriptor/layout changes; it should not rewrite arbitrary
post-link code literals to move the shared writable data partition.

Before implementing this, CI must prove that the custom target resolves the
profile-selected linker script, that the generated ELF contains the expected
absolute symbols, and that both the startup MMU literal block and Go-level
`machine.Flash` bounds refer to the same profile partition. The current
fixture does not yet prove those properties.


## 15. Explicit S3 persistent flash-data partition contract

The board profile schema now carries `flash_data_offset_bytes` and
`flash_data_size_bytes`. Classic ESP32 profiles must leave both at zero;
S3 profiles must provide a positive 64 KiB-aligned range after slot B, within
physical flash and within the first 16 MiB addressable by the pinned TinyGo S3
flash MMU layout. The generator exports these values to Go, C and shell
artifacts so the future bootloader and build pipeline share one canonical
geometry.

CI now exercises the linker override using a synthetic test partition at
`0x400000..0x800000` on a 16 MiB fixture. These numbers are test inputs only;
they are not an approved ESP32-S3-DevKitC-1 product flash layout. The helper
copies the pinned TinyGo v0.45.0 S3 linker script, replaces exactly the
known flash-data assignments, appends MMU-window assertions, and emits a
custom TinyGo target that inherits the exact N16R8 board target. It fails
closed if the upstream linker block changes.

The resulting ELF inspection checks that `__flash_data_phys`,
`_flash_data_phys_end`, the virtual `__flash_data_start/end` bounds and the
startup MMU literal block all agree with the selected partition. It also
checks the emitted ESP binary payload against the ELF. The S3 application
packager, bootloader, emulator and final physical layout remain unimplemented
and disabled.


## 16. ESP32-S3 OTA image relocation (validation-only stage)

The OTA image packager now has a dedicated ESP32-S3 path. It reads the pinned
TinyGo ELF linker symbols, checks the emitted binary's RAM segments and
flash-mapped payloads against that ELF, verifies the original ESP checksum and
SHA-256, then recalculates IROM/DROM physical page bases for each A/B slot
after accounting for the 128-byte image descriptor. It patches only the two
slot-dependent flash-address words in the ROM-loaded data segment. The
profile-selected `machine.Flash` partition mapping remains fixed and shared
between both slots.

CI packages the real TinyGo S3 fixture twice using a synthetic test profile,
then checks both descriptor-prefixed images, their segment checksums, appended
SHA-256 digests, sizes and independent slot relocation. The synthetic
`0x400000..0x800000` data range and test slot geometry are validation inputs,
not an approved product layout.

This does not enable ESP32-S3 OTA installation. S3 packaging is currently
limited to unsigned validation images with no OTA metadata. Signed S3 releases
are rejected until the S3 bootloader platform, image-loading path and rollback
behavior are implemented and tested. No S3 physical hardware has been tested.


## 17. Reserve the ESP32-S3 second-stage bootloader RAM

Inspection of the actual TinyGo fixture from CI #355 exposed a gap between
the stock TinyGo S3 memory map and the memory contract used by Espressif's
second-stage bootloader. TinyGo's stock application linker exposes the full
416 KiB SRAM1 IRAM and DRAM windows to application segments. ESP-IDF v5.5's
S3 bootloader instead reserves dedicated upper internal-RAM regions for its
entry stub, loader code, data and stack overhead.

The ESP-IDF v5.5 linker script
[bootloader.ld](https://github.com/espressif/esp-idf/blob/v5.5/components/bootloader/subproject/main/ld/esp32s3/bootloader.ld)
defines these regions:

| Region | Address range | Purpose |
|---|---|---|
| Bootloader entry/stub IRAM | 0x403C8700..0x403CB700 | Initial entry and startup code; reclaimable after control enters loader code |
| Bootloader loader IRAM | 0x403CB700..0x403D2700 | Shared boot policy and S3 platform backend while loading the app |
| Bootloader DRAM | 0x3FCE2700..0x3FCE7700 | Bootloader data, BSS and constants |
| Bootloader stack safety area | 0x3FCE7700..0x3FCE9700 | Reserved for startup stack overhead |

The TinyGo app's loadable static segments must not overlap the active loader
text or DRAM regions. The profile-generated TinyGo target now reduces the
application's static DRAM and IRAM windows to end at
0x3FCDB700 and 0x403CB700, respectively. These are the lower bounds
before the active bootloader loader region; the application heap is a
post-handoff runtime allocation and is not a loadable image segment.

The ELF inspector now checks every non-empty PT_LOAD segment against the
permitted internal DRAM, IRAM, IROM and DROM windows. It rejects segments
that overlap the bootloader's active regions, enter SRAM0, or target PSRAM
before the bootloader has initialized it. The target-preparation tests also
fail closed if the pinned TinyGo internal-RAM linker block changes.

This is a linker/ELF contract only. The S3 bootloader itself is not yet built,
and the memory contract still needs confirmation in the S3 emulator before
any S3 image can be considered bootable.



## 18. First ESP32-S3 bootloader backend (build-only)

A dedicated S3 bootloader backend now exists alongside the classic ESP32
backend. It has its own ROM entry stub, linker script and platform source;
the shared A/B state machine and image descriptor policy remain in
`bootloader/core`.

The S3 linker layout follows the ESP-IDF v5.5 bootloader memory contract:
the entry stub is placed in the reclaimable IRAM region at
`0x403C8700..0x403CB700`, active loader code in
`0x403CB700..0x403D2700`, and loader data/BSS in
`0x3FCE2700..0x3FCE7700`. Linker assertions fail if these boundaries move
or if the loader overflows its reserved IRAM/DRAM.

The platform backend uses the ESP32-S3 ROM SPI-flash read/write/erase and
unlock entry points, S3-specific watchdog registers, and S3 eFuse fields.
Runtime variant detection requires QFN56 package code 0 plus embedded
8-MB PSRAM capability; unknown combinations return an unsupported variant.
The wafer revision decoder follows the ESP-IDF/esptool ECO0 compatibility
rule. This is a chip identity check, not proof that the development board's
external 16-MB flash or PCB wiring matches its published module specification.

S3 application images contain both RAM-loaded segments and flash-mapped
IROM/DROM segments. The bootloader validates every segment and the complete
image checksum before loading. It copies only internal IRAM/DRAM segments;
IROM/DROM bytes remain in flash. TinyGo v0.45.0's S3 entry stub then
configures the cache/MMU mappings from the linker/relocator values embedded
in the loaded `.data` segment, including the shared `machine.Flash` region.
PSRAM load segments are rejected; PSRAM initialization belongs to the
application startup.

CI now generates a temporary S3 test-profile header, cross-builds the
second-stage bootloader with the ESP-IDF v5.5 S3 toolchain, creates an
ESP32-S3 boot image, checks its size against the boot-state sector boundary,
and uploads it as a short-retention artifact. The test profile and its flash
geometry are synthetic validation inputs only.

**This is not yet a bootable or supported S3 release.** The S3 backend still
requires ROM-to-bootloader-to-TinyGo emulator coverage, A/B state and rollback
tests, flash-operation fault tests, and eventual physical validation on the
ESP32-S3-DevKitC-1-N16R8. Signed S3 OTA publishing remains disabled.
