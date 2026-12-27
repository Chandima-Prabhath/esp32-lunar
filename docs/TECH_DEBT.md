# Technical Debt Register

Last reviewed: 2026-12-28  
Active engineering branch: `experimental`

The three-pass audit and subsequent remediation work have been consolidated. The historical audit reports remain immutable evidence; this register reflects the current repository state. “Resolved” means the identified code/design flaw is no longer present. It does not imply physical qualification.

## Critical / release-blocking

| ID | Finding | Current status | Remaining acceptance criteria |
|---|---|---|---|
| TD-001 | OTA network client was disconnected from the signed flash transaction. | Partially resolved | Direct GitHub Releases HTTPS, signed manifest verification, bounded streaming and stage-specific flash errors are implemented. TLS certificate/hostname verification is still disabled, the physical `FlashFailure` stage has not been established on hardware, and OTA remains unscheduled. |
| TD-002 | Duplicate Go OTA v2 tooling. | Resolved | Rust `lunar-core` and the Rust release tool are canonical. |
| TD-003 | Device identity is partly derived from compile-time constants. | Partially resolved | Runtime silicon variant/revision and flash JEDEC identity are checked; binary product/board/layout IDs are generated from the canonical profile. A real physical board-revision source is still unavailable, so stable/production OTA remains blocked. |
| TD-004 | OTA version floor and journal recovery. | Partially resolved | Two-slot journal, pending-image reconciliation, rollback/confirmation and version-floor emulator tests exist. Full power-loss injection at every write/activation boundary and hardware-backed anti-rollback remain open. |
| TD-005 | Development and production signing trust are not separated in firmware. | Open / release blocker | Production keyring, offline custody, rotation, revocation and recovery must be designed and qualified. |
| TD-006 | Legacy Worker OTA path is not the approved device transport. | Partially resolved | Current firmware uses direct GitHub Releases HTTPS; Worker code is legacy and not active. TLS verification and final transport qualification remain open. |
| TD-007 | Full device-side OTA has not been exercised on physical hardware. | Open | One USB migration flash to manifest schema v2, followed by controlled physical OTA qualification, is still required. No hardware was flashed during this work. |

## High priority

| ID | Finding | Current status | Remaining acceptance criteria |
|---|---|---|---|
| TD-008 | Runtime partition/flash layout validation was incomplete. | Partially resolved | Runtime partition validation and factory-boot flash-adapter emulator coverage exist. Physical flash geometry and endurance still require BOM and board qualification. |
| TD-009 | Startup health confirmation is not full product-health proof. | Partially resolved | Required firmware startup milestones and rollback confirmation exist. Real LED-driver, customer-control and long-duration product health criteria remain to be defined. |
| TD-010 | Local control API has no authentication and uses mutating GET routes. | Open / release blocker | Replace state-changing GET routes with authenticated requests; define per-device credential provisioning/rotation, authorization and request/rate limits. Do not expose TCP port 80 beyond the trusted LAN. |
| TD-011 | Wi-Fi credentials are plaintext in flash and coupled to general settings. | Open | Define protected credential storage, provisioning lifecycle, transactional replacement and erasure. |
| TD-012 | OTA transport RAM/stack and TLS memory need measurement. | Open | Measure peak memory under HTTPS/OTA and concurrent control traffic on each qualified target. |
| TD-013 | OTA power-loss coverage is incomplete. | Partially resolved | Emulator tests cover factory boot, flash adapter, settings map, rollback, confirmation and version floor. Exhaustive reset-point and flash-operation fault injection remains. |
| TD-014 | Development release publishing is not production qualification. | Open | Keep development signing and manual OTA release publishing separate from stable/client release. Validate immutable assets and signing independently. |
| TD-015 | Stable release profile and production channel are intentionally absent. | Open / release blocker | Enable only after board, key custody, verified transport and product qualification. |

## Medium priority

| ID | Finding | Current status | Remaining acceptance criteria |
|---|---|---|---|
| TD-016 | Customer Wi-Fi onboarding is not implemented. | Open | Credential-only onboarding, bounded portal lifetime, recovery and credential replacement. |
| TD-017 | Physical LED driver is not selected or implemented. | Open | Finalize warm-white strip/driver electrical interface and implement a fault-aware abstraction. |
| TD-018 | 24/7 power, heat and Wi-Fi duty-cycle behavior is unqualified. | Open | The pinned esp-radio default is `PowerSaveMode::None`; measure current/temperature and qualify a modem-sleep policy against control latency and OTA reliability. |
| TD-019 | Manufacturing provisioning/recovery process is incomplete. | Open | Board identity, provisioning fixtures, factory tests and safe recovery. |
| TD-020 | Key rotation and compromised-key recovery are not implemented. | Open | Trust-anchor overlap, revocation and recovery. |
| TD-021 | Branch protection and merge controls need repository-level verification. | Open | Verify repository rulesets and required checks; do not assume workflow filters enforce policy. |

## Current implementation facts

- Manifest schema v2 uses versioned 128-bit binary IDs derived from full profile names. Existing prototype firmware needs one USB update; no legacy parser is retained.
- Firmware diagnostics use the allocation-free structured UART logger; the only direct `println!` uses are its backend and the panic fallback.
- Flash adapter errors retain the failing stage instead of collapsing every flash operation into one generic `FlashFailure`.
- CI passes the portable tests, classic ESP32 build, factory-boot flash adapter, settings-map emulator, rollback/confirmation/version-floor tests and ESP32-S3 portability build/emulator.
- The current transport is direct GitHub Releases HTTPS with TLS certificate verification disabled. Signed metadata authenticates firmware; the transport itself is not authenticated.
- The local control API remains unauthenticated and uses state-changing GET routes.
- The Wi-Fi modem power-save mode is not enabled; current default is `None`.

## Historical audit evidence

The original evidence and detailed finding IDs remain in the immutable reports:
- [Pass 1 — implementation review](audits/2026-12-27-pass-1-implementation-review.md)
- [Pass 2 — architecture and security](audits/2026-12-27-pass-2-architecture-security.md)
- [Pass 3 — independent challenge](audits/2026-12-27-pass-3-independent-challenge.md)
- [Dependency-ordered remediation plan](audits/2026-12-27-remediation-plan.md)

Do not resolve individual rows with isolated patches that bypass their acceptance criteria.

## Current boundaries

- OTA transport remains unscheduled and not physically qualified.
- The legacy Cloudflare Worker is not deployed or used by the current firmware.
- Stable OTA publishing remains disabled; the signed development OTA release job was not run by the CI builds.
- The CI development flashing package is a build artifact on `rust-esp32-artifacts`, not a client release.
- No production signing key is present in CI.
- Physical eFuse programming remains disabled.
- No physical flash, eFuse operation, OTA deployment or production release occurred during this work.
