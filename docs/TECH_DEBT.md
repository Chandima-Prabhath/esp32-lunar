# Technical Debt Register

Last reviewed: 2026-12-27
Active engineering branch: experimental

The three-pass engineering audit is complete. The consolidated, dependency-ordered remediation architecture is documented in [the remediation plan](audits/2026-12-27-remediation-plan.md). The plan groups the 32 audit findings by root cause and defines implementation phases, safety gates and measurable acceptance criteria.

This is a living register. "Resolved" means the repository no longer contains the identified design flaw; it does not imply physical qualification. No physical ESP32 flashing, OTA deployment or eFuse programming has been done as part of this audit.

## Critical / release-blocking

| ID | Finding | Status | Required outcome |
|---|---|---|---|
| TD-001 | OTA network client was disconnected from the signed flash transaction. | Partially resolved | A network client, signed-manifest fetch, streaming sink and check_and_install exist, but active transport is plain HTTP and not the approved direct GitHub verified-HTTPS design. Keep scheduling disabled until the new transport and recovery path qualify. |
| TD-002 | Duplicate Go OTA v2 tooling. | Resolved | Rust lunar-core and lunar-release are canonical. |
| TD-003 | Device identity is partly derived from compile-time constants. | Open | Use immutable runtime silicon/flash identity plus provisioned physical board identity; never substitute profile minima. |
| TD-004 | OTA version floor and journal recovery. | Open | Seed from running image; distinguish erased/corrupt/torn states; bind pending state to actual running image; exhaustive reset-point tests. |
| TD-005 | Development and production signing trust are not separated in firmware. | Open / release blocker | Production keyring, rotation/recovery and offline custody. |
| TD-006 | Legacy Worker OTA path is not the approved long-term transport. | Open | Direct GitHub Releases verified HTTPS; retain Worker source until new transport is proven. No deployment without approval. |
| TD-007 | Full device-side OTA has not been exercised on physical hardware. | Open | Controlled physical qualification only after explicit approval. |

## High priority

| ID | Finding | Status | Required outcome |
|---|---|---|---|
| TD-008 | Runtime partition/flash layout validation is incomplete. | Open | Verify actual partition table, flash geometry and region ownership before writes. |
| TD-009 | Startup health confirmation is not full product-health proof. | Open | Require real network/control/LED readiness and product-level diagnostics. |
| TD-010 | Local control API has no authentication and uses mutating GET routes. | Open | Authenticated, authorized methods, safe pairing, origin/replay protection and correct HTTP semantics. |
| TD-011 | Wi-Fi credentials are plaintext in flash and coupled to general settings. | Open | Separate credential lifecycle and protected storage; transactional provisioning and erasure. |
| TD-012 | OTA transport RAM/stack and TLS memory need measurement. | Open | Measure peak memory under TLS, OTA and concurrent control traffic on each target. |
| TD-013 | OTA power-loss coverage is incomplete. | Open | Exhaustive reset-point and flash-operation fault injection. |
| TD-014 | Development release publishing is not production qualification. | Open | Keep manual development-only flow; validate immutable assets and signing separately. |
| TD-015 | Stable release profile and production channel are intentionally absent. | Open / release blocker | Only after board, key custody, transport and product qualification. |

## Medium priority

| ID | Finding | Status | Required outcome |
|---|---|---|---|
| TD-016 | Customer Wi-Fi onboarding is not implemented. | Open | Credential-only onboarding, bounded portal lifetime and recovery. |
| TD-017 | Physical LED driver is not selected or implemented. | Open | Finalize warm-white strip/driver electrical interface and implement fault-aware abstraction. |
| TD-018 | 24/7 power, heat and Wi-Fi duty-cycle behavior is unqualified. | Open | Measure radio policy, power, temperature, brownouts and long-duration behavior. |
| TD-019 | Manufacturing provisioning/recovery process is incomplete. | Open | Board identity, provisioning, fixture tests and safe recovery. |
| TD-020 | Key rotation and compromised-key recovery are not implemented. | Open | Trust-anchor overlap, revocation and recovery. |
| TD-021 | Branch protection and merge controls need repository-level verification. | Open | Verify repository rulesets and required checks; do not assume workflow filters enforce policy. |

## Additional audit findings

The full evidence and exact finding IDs remain in the three immutable audit reports:
- [Pass 1 — implementation review](audits/2026-12-27-pass-1-implementation-review.md)
- [Pass 2 — architecture and security](audits/2026-12-27-pass-2-architecture-security.md)
- [Pass 3 — independent challenge](audits/2026-12-27-pass-3-independent-challenge.md)

The remediation plan is authoritative for dependency order and acceptance criteria. Do not resolve individual rows with isolated patches that bypass those criteria.

## Current boundaries

- OTA transport remains unscheduled and unqualified.
- Cloudflare Worker source is not deployed.
- No OTA release assets have been published as part of this work.
- No production signing key is present in CI.
- Physical eFuse programming remains disabled.
- No physical flash, eFuse operation, OTA deployment or production release has occurred.
