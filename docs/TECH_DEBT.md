# Technical debt register

Last reviewed: 2026-12-28  
Active engineering branch: `experimental`

This register describes current known gaps. The dated reports in [audits/](audits/) are historical evidence, not live status documents. “Implemented” does not mean physically qualified.

## Critical path

| ID | Finding | Status | Acceptance criteria |
|---|---|---|---|
| TD-001 | Physical GitHub HTTPS OTA request fails with `TcpError(Other)`. | Open | Isolate the failing stream-I/O layer and complete controlled physical OTA validation. |
| TD-002 | OTA path has not completed end-to-end on physical hardware. | Open | Demonstrate manifest fetch, signature verification, image stream, flash/readback, activation, health confirmation and rollback on the supported board. |
| TD-003 | Runtime hardware identity is incomplete. | Partially resolved | Runtime MCU/flash checks exist; qualify a real board-revision source and manufacturing identity. |
| TD-004 | Version floor is flash-backed, not hardware-backed. | Partially resolved | Journal and emulator recovery tests exist; qualify a monotonic production anti-rollback mechanism. |
| TD-005 | Production signing-key custody and separation are incomplete. | Open | Define production keyring, offline custody, rotation, revocation and recovery. |
| TD-006 | Local control API is unauthenticated and uses mutating GET routes. | Open | Add authentication/authorization, safe state-changing methods, provisioning and request limits. |
| TD-007 | Wi-Fi credentials lack a production protection lifecycle. | Open | Define protected storage, provisioning, replacement and erasure. |

## High priority

| ID | Finding | Status | Acceptance criteria |
|---|---|---|---|
| TD-008 | OTA transport memory and task-stack headroom need physical measurement. | Open | Measure peak heap/stack during HTTPS and OTA with local control active. |
| TD-009 | Exhaustive OTA power-loss coverage is incomplete. | Partially resolved | Add reset/fault injection at each persistent-state, erase, write and activation boundary. |
| TD-010 | Wi-Fi power and thermal behavior are unqualified. | Open | Measure continuous current and temperature; choose a power policy against control latency and OTA reliability. |
| TD-011 | Customer Wi-Fi onboarding is not implemented. | Open | Implement bounded credential-only onboarding and safe recovery/replacement. |
| TD-012 | Physical LED driver is not selected or implemented. | Open | Finalize warm-white strip/driver interface and implement fault-aware output control. |

## Manufacturing and release

| ID | Finding | Status | Acceptance criteria |
|---|---|---|---|
| TD-013 | Manufacturing identity and recovery are incomplete. | Open | Define per-profile provisioning, factory tests, traceability and recovery. |
| TD-014 | Production board profile is not approved. | Open | Confirm MCU/module, flash, crystal, GPIO, partition and bootloader compatibility. |
| TD-015 | Stable release process is intentionally disabled. | Open | Complete production gates, key custody and explicit owner approval. |
| TD-016 | Repository branch protection/rulesets need verification. | Open | Verify required checks and branch restrictions at repository level. |

## Current facts and boundaries

- Rust is the sole active device-firmware implementation.
- The active OTA transport uses Nanofish 0.18.0, embedded-tls 0.19.0 and Embassy networking.
- TLS certificate verification is deliberately disabled by project decision; it is not tracked as a missing feature.
- The 2026-12-28 physical test passed boot, identity, Wi-Fi association and DHCP, but the GitHub request failed with `TcpError(Other)`. No OTA installation occurred.
- Host TLS/HTTP integration tests do not prove ESP32 radio/socket behavior.
- ESP32-S3 is compile/emulator portability only.
- The legacy Cloudflare Worker is not used by current firmware OTA.
- Development flashing artifacts are not signed OTA releases or client releases.
- Physical eFuse programming remains disabled.
- No physical board should be flashed, no service deployed and no release published without explicit authorization.

## Historical audit evidence

- [Pass 1 — implementation review](audits/2026-12-27-pass-1-implementation-review.md)
- [Pass 2 — architecture and security](audits/2026-12-27-pass-2-architecture-security.md)
- [Pass 3 — independent challenge](audits/2026-12-27-pass-3-independent-challenge.md)
- [Dependency-ordered remediation plan](audits/2026-12-27-remediation-plan.md)

These reports are preserved as snapshots. Use this register for current status.
