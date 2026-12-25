# Multi-MCU Firmware Architecture

**Status:** Proposed architecture decision for review  
**Working branch:** `dev`  
**Scope:** Add ESP32-S3-DevKitC-1-N16R8 as the second supported development target while preserving the existing classic ESP32 prototype.

## 1. Objective

Make one Moon Lamp firmware repository and product codebase build for multiple Espressif MCU families without pretending that their boot ROMs, memory maps, flash APIs, startup code, or toolchains are interchangeable.

The initial targets are:

1. **Classic ESP32** — current generic 30-pin development board; physically validated.
2. **ESP32-S3** — Espressif ESP32-S3-DevKitC-1-N16R8; candidate target until its physical board arrives and is tested.

The goal is not one universal binary or one universal second-stage bootloader. Each target gets a separately built, explicitly identified firmware image and bootloader, while product behavior and protocol logic remain shared where the hardware contract genuinely permits it.

## 2. Architectural decisions

### 2.1 Separate product, MCU platform, and board

Use three distinct layers:

- **Product/common layer:** Moon Lamp behavior, configuration model, OTA state machine, signed metadata parsing, compatibility policy, A/B selection policy, rollback policy, and hardware-independent services.
- **MCU platform layer:** architecture/ISA, startup and linker rules, ROM/SDK integration, eFuse/chip identity detection, flash/cache operations, memory map, interrupt/watchdog handling, and emulator configuration.
- **Board profile:** exact board/module identity, selected MCU profile, external flash capacity and layout, PSRAM configuration, crystal/clock configuration, TinyGo target, peripheral wiring, and electrical constraints. Unknown wiring remains unknown.

An MCU profile must not absorb board-specific flash, crystal, GPIO, regulator, or per-unit security state. A board profile must reference exactly one MCU profile.

### 2.2 Build a bootloader per MCU platform

Keep a shared bootloader core, but produce a distinct bootloader binary for each supported MCU platform.

The shared core owns:
- boot-state record validation and durable transitions;
- A/B slot selection;
- pending/trying/confirmed state handling and rollback;
- product/board/MCU compatibility policy;
- image descriptor parsing and common structural checks;
- fail-closed behavior and boot decision reporting.

The platform backend owns:
- ROM flash read/write/erase implementation;
- chip and silicon-revision detection;
- package/variant identification;
- watchdog handling;
- memory and segment allow-lists;
- startup assembly and linker script;
- ROM logging/flush functions;
- cache/MMU and architecture-specific handoff requirements.

The platform backend exposes a small, documented interface to the shared core. Do not put raw register addresses or ROM function addresses in shared code.

A build must select one platform explicitly. There is no runtime attempt to detect an unknown CPU architecture using a binary compiled for a different ISA.

### 2.3 Keep application hardware access behind platform interfaces

The application follows the same boundary. OTA policy and protocol code remain shared; flash access, runtime MCU identity, radio control, and board peripherals use platform-specific implementations.

The current `ota/flash_esp32.go` must not become a large switch statement containing multiple MCU register maps. Prefer separate platform files/packages with mutually exclusive build constraints and compile-time selection. Shared OTA code must not import a classic-ESP32 implementation directly.

Do not implement LED GPIO or driver behavior as part of this milestone. The lamp LED and electrical interface are not finalized.

### 2.4 Make profile selection explicit and validated

The build pipeline receives one board profile. That profile references an MCU profile and selects:
- MCU platform backend and compiler/linker configuration;
- TinyGo target;
- bootloader toolchain and platform source set;
- flash geometry and A/B layout;
- PSRAM and clock settings, only where verified;
- generated application, bootloader, and host-tool identity constants.

The profile generator must reject unsupported combinations. It must not infer a platform from a board-name substring or silently fall back to classic ESP32 defaults.

Separate generated outputs by target/platform where required. Avoid overwriting one shared generated file with whichever profile happened to build last.

### 2.5 Preserve strict OTA compatibility

A firmware release is compatible only with the exact product, board policy, MCU family/variant/revision range, flash layout, and bootloader ABI it declares. Server-side filtering is convenience only; the device remains authoritative.

The current OTA descriptor already carries MCU family and variant fields. Add explicitly assigned identifiers for ESP32-S3 and tests for unknown identifiers. Do not widen compatibility to an entire MCU family unless the platform backend and memory/flash constraints have been validated.

A bootloader ABI change must be intentional and versioned. If the shared-core/platform boundary requires an ABI change, bump the ABI and require USB reinstallation of the development prototype. Do not silently reinterpret existing boot-state or image descriptor fields.

Keep stable and development release identities/channels isolated. Adding S3 must not enable stable publishing or allow an S3 image onto the current ESP32 board.

### 2.6 Emulator is a target-specific validation layer

Each target's emulator test must boot the actual target-specific merged flash image through the emulated ROM, the target's custom bootloader, and the real TinyGo application startup.

The emulator configuration, eFuse fixture, flash geometry, PSRAM configuration, and CPU selection are platform-specific. Do not reuse an ESP32 fixture for S3.

A passing emulator test is necessary but not sufficient for board verification. The S3 board remains a candidate until physical checks pass.

## 3. Target identity and candidate status

| Target | Board | MCU | Status |
|---|---|---|---|
| Existing | `generic-esp32-devkit-30pin` | ESP32-D0WD-V3 | Physically booted and OTA-tested |
| New | `esp32-s3-devkitc-1-n16r8` | ESP32-S3R8 (candidate from the module specification; physical chip identity/revision pending) | Candidate; physical validation pending; TinyGo target `esp32s3-n16r8-devkit` |

The board name indicates the N16R8 configuration (16 MB flash and 8 MB octal PSRAM). The profile must still distinguish the board's published specification from physical discovery. Do not mark flash, PSRAM, crystal, revision, or peripheral details physically verified before the board is available.

The pinned TinyGo v0.45.0 source contains the target `esp32s3-n16r8-devkit`. It inherits the ESP32-S3 target, enables the `esp32s3_n16r8_devkit` and `machine.psram` build tags, and declares an 8 MB PSRAM region. This is the correct starting target for the named board; it is not named `esp32s3-devkitc-1-n16r8`. Target availability alone does not prove this repository's application, custom bootloader, or OTA path works. See the [TinyGo v0.45.0 target definition](https://github.com/tinygo-org/tinygo/blob/v0.45.0/targets/esp32s3-n16r8-devkit.json) and [board pin mapping](https://github.com/tinygo-org/tinygo/blob/v0.45.0/src/machine/board_esp32s3-n16r8-devkit.go).

## 4. Proposed repository structure

This is a target shape, not a requirement to move every file in one commit:

```text
mcu/
  esp32-d0wd-v3.yaml
  esp32-s3-<verified-variant>.yaml

platform/
  esp32/
    bootloader/       # classic ESP32 ROM, registers, linker/startup
    ota/              # classic ESP32 flash and identity backend
    emulator/
  esp32s3/
    bootloader/       # S3 ROM, registers, linker/startup
    ota/              # S3 flash and identity backend
    emulator/

bootloader/
  core/               # shared A/B state machine and image policy
  interface/          # platform contract

boards/
  generic-esp32-devkit-30pin/
    board.yaml
    firmware-profile.json
  esp32-s3-devkitc-1-n16r8/
    board.yaml
    firmware-profile.json

tools/
  board/
  emulator/
  flash/

docs/
  MULTI_MCU_ARCHITECTURE.md
  MULTI_MCU_AUDIT.md
```

The actual directory layout may be adjusted to fit TinyGo and ESP-IDF toolchain constraints. The boundary is mandatory; these exact folder names are not.

## 5. Build and test contract

For each selected board profile, CI must independently:

1. Validate the board profile and its referenced MCU profile.
2. Generate target-specific identity and flash-layout artifacts.
3. Build the application using the pinned TinyGo version and exact target.
4. Build the matching platform bootloader using its matching toolchain.
5. Check bootloader size against the profile's reserved region.
6. Package both OTA slots and validate their descriptors and hashes.
7. Run unit tests for shared boot-state, compatibility, image parsing, and rollback logic.
8. Assemble a target-specific flash image and emulator eFuse/device fixture.
9. Boot ROM -> platform bootloader -> TinyGo startup -> application main.
10. Exercise A/B selection, pending confirmation, rollback, corrupt-image rejection, and cross-target rejection in emulation.

The matrix must fail if a profile accidentally selects the wrong platform, compiler, linker script, emulator, or generated identity.

## 6. Delivery sequence and gates

### Milestone 0 — Architecture audit and decision (this change)
- Record classic-ESP32-specific assumptions.
- Define shared/platform/board boundaries.
- Identify generator, profile schema, OTA and CI changes required.
- No runtime behavior or flash format changes.

**Exit gate:** audit and architecture decision are committed and reviewed.

### Milestone 1 — Profile and build-system separation
- Extend profile schema to reference MCU platform independently from MCU silicon identity.
- Add a candidate ESP32-S3 board profile based only on official board specification.
- Make generator outputs target-aware and deterministic.
- Add explicit platform selection to build scripts and CI.
- Keep classic ESP32 output byte-for-byte/functionally unchanged where practical.

**Exit gate:** both targets can be selected and independently build their application/toolchain artifacts; no S3 bootloader claims until the S3 backend exists.

### Milestone 2 — Shared bootloader core and platform backends
- Extract portable state machine and descriptor/policy code.
- Keep the existing classic ESP32 backend working and test it against current physical behavior.
- Implement S3 startup, linker, ROM flash operations, chip identity, memory validation, and handoff based on authoritative S3 sources.
- Implement the matching application flash/identity backend.
- Bump ABI only if the actual interface/contract requires it.

**Exit gate:** both target-specific bootloaders pass host tests and their own emulator boot path.

### Milestone 3 — Dual-target OTA and regression coverage
- Build and sign target-specific artifacts.
- Verify device-side rejection of cross-board and cross-MCU metadata/images.
- Exercise A/B update, confirmation, power-loss-safe state transitions, rollback, and malformed images on both emulators.
- Keep stable publishing disabled until a production board is separately verified.

**Exit gate:** all CI matrix checks pass; classic ESP32 physical regression remains successful.

### Milestone 4 — Physical S3 validation (when the board arrives)
- Discover chip, revision, flash ID/capacity, PSRAM and board identity read-only.
- Compare discovery with the candidate profile and official board documentation.
- USB flash and capture ROM -> bootloader -> application logs.
- Test Wi-Fi, OTA update, confirmation, rollback, and sustained operation.
- Promote profile status only after evidence is recorded.

**Exit gate:** physical S3 validation report is reviewed. Emulation alone cannot promote the board to verified.

## 7. Non-goals

- No universal bootloader binary.
- No speculative support for every ESP32 family.
- No separate repository or duplicated Moon Lamp application per MCU.
- No guessed GPIO assignments or LED driver implementation.
- No physical flash/eFuse writes during discovery.
- No hardware flashing or deployment from CI.
- No stable release enablement as a side effect of adding a second target.

## 8. Safety rule for the existing prototype

The current classic ESP32 board is working. Until the new architecture passes its own tests, keep its existing build, bootloader, flash layout, OTA channel, and physical workflow intact. Refactors must be incremental, test-gated, and reversible. Never use an S3 artifact on the classic ESP32 or vice versa.


## 8. Development OTA publishing is opt-in

A push to `dev` runs build, test, and emulator validation only. It must not create a versioned GitHub prerelease or update the mutable development OTA feed automatically. Publishing a development OTA release is a separate, explicit `workflow_dispatch` action with the `publish_development` input enabled. This keeps routine implementation commits and CI runs from producing release artifacts or tags. Stable publishing remains separately gated by the production release settings on `main`.


## 9. Generated application identities are target-scoped

The board-profile generator writes one Go identity source per MCU platform under `ota/` (for example, `board_profile_esp32.go` and `board_profile_esp32s3.go`). Each generated source carries the matching TinyGo build constraint. This prevents two profiles from defining the same identity constants in one application build and prevents an ESP32-S3 build from accidentally consuming the classic ESP32 profile. Generated C headers remain in their matching bootloader platform directories.
