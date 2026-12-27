# Technical Debt Register

Last reviewed: 2026-12-27
Active engineering branch: `experimental`

The three-pass engineering audit is complete. See [Pass 1](audits/2026-12-27-pass-1-implementation-review.md), [Pass 2](audits/2026-12-27-pass-2-architecture-security.md), and [Pass 3](audits/2026-12-27-pass-3-independent-challenge.md). Findings are ready for consolidation into a dependency-ordered remediation architecture; no product-code fixes were applied during the audits.

This is a living register. "Resolved" means the repository no longer contains
the identified design flaw; it does not imply physical qualification. No
physical ESP32 flashing, OTA deployment or eFuse programming has been done as
part of this audit.

## Critical / release-blocking

| ID | Finding | Status | Required outcome |
|---|---|---|---|
| TD-001 | OTA network client was disconnected from the signed flash transaction. | Partially resolved | Nanofish plain-HTTP client over Embassy TCP/DNS, signed-manifest fetch, streaming sink and `check_and_install` now exist; no TLS feature is enabled. Live hosting compatibility and exhaustive fault injection remain open. A persistent software version journal is integrated; keep scheduling disabled until runtime identity and live end-to-end recovery tests pass. |
| TD-002 | Go OTA v2 host tooling duplicated the Rust manifest/release implementation. | Resolved in this change | Remove Go module, v2 packages and Go CI; Rust `lunar-release` is canonical. |
| TD-003 | Device identity is still partly derived from compile-time constants. | Open | Read actual chip family/variant/revision and flash capacity; compare to profile before erase. |
| TD-004 | OTA version floor is software-persistent but not hardware-backed. | Partially resolved | Two-slot CRC journal stages candidates before activation and commits after health confirmation. Qualify hardware-backed anti-rollback for production; a full flash rewrite can erase the journal. |
| TD-005 | Development and production signing trust are not separated in firmware. | Open / release blocker | Introduce a production keyring/trust-anchor migration and offline production key custody. Current key is development-only. |
| TD-006 | Cloudflare Worker source is updated but not deployed or proven to serve unredirected HTTP. | Open | Deploy only with explicit approval; test plain HTTP (no redirect), release redirects, lengths and streaming against GitHub assets. |
| TD-007 | Full device-side OTA has not been exercised on physical hardware. | Open | Controlled test of network download, inactive-slot writes, readback, boot, confirmation and rollback. Never flash without approval. |

## High priority

| ID | Finding | Status | Required outcome |
|---|---|---|---|
| TD-008 | Runtime partition/flash layout validation is incomplete. | Partially resolved | Build-time CSV/profile checks exist; add runtime flash-size and active-slot geometry checks. |
| TD-009 | Startup health confirmation is not yet a full product-health proof. | Partially resolved | Existing milestones cover config, radio, network tasks, listener and lamp tick; add real LED driver and product-level fault criteria. |
| TD-010 | Local control API has no authentication. | Open | Add device-bound credentials, authorization, replay protection and safe pairing. |
| TD-011 | Wi-Fi credentials are stored without a production protection model. | Open | Define protected storage, reset semantics, provisioning and credential-erasure behavior. |
| TD-012 | OTA transport buffers and task memory need measurement on the 4 MiB prototype. | Open | Measure peak static RAM, stack high-water marks and fragmentation under concurrent local control; TLS record buffers have been removed. |
| TD-013 | OTA fault injection does not yet cover every power-loss boundary. | Partially resolved | Transaction and bootloader emulator tests exist; add failure injection for every erase/write/readback/otadata boundary. |
| TD-014 | Development release publishing has not been exercised with a real signing secret. | Open | Configure the development-only Actions secret and validate a manually dispatched package/release. No automatic publishing. |
| TD-015 | Stable release profile and production channel are intentionally absent. | Open / release blocker | Create only after production board selection, production trust-anchor separation and qualification. |

## Medium priority

| ID | Finding | Status | Required outcome |
|---|---|---|---|
| TD-016 | Customer Wi-Fi onboarding is not implemented. | Open | Credential-only onboarding, bounded portal lifetime and robust recovery. |
| TD-017 | Physical LED driver is not selected or implemented. | Open | Finalize warm-white strip/electrical interface and add a hardware abstraction with fault handling. |
| TD-018 | 24/7 power, heat and Wi-Fi duty-cycle behavior is unqualified. | Open | Measure sleep/reconnect strategy, thermal envelope and long-duration stability. |
| TD-019 | Manufacturing provisioning/recovery process is incomplete. | Open | Define board profiles, serial identity, provisioning, test fixtures and safe recovery. |
| TD-020 | Key rotation and compromised-key recovery are not implemented. | Open | Design trust-anchor overlap, revocation and recovery before production. |
| TD-021 | Branch protection and merge controls need repository-level verification. | Open | Require CI on PRs into `dev` and owner approval for `main`; do not assume workflow filters enforce repository rules. |

## Resolved in the Rust OTA v3 migration

- The duplicate Go OTA v2 manifest, compatibility and ESP-image validators are
  retired; Rust `lunar-core` and `lunar-release` are the canonical code.
- The Worker no longer serves the old v2 metadata/signature endpoints.
- Worker routes, release tooling and asset names use one manifest and one raw
  firmware image.
- The JSON board-profile mirror is retired; TOML is canonical.
- CI no longer resolves a Go module or compares a second Go public key.
- OTA transport uses a fixed Worker origin and plain HTTP, with Ed25519
  release authenticity independent from TLS certificate trust.
- Image bytes are streamed into the inactive-slot transaction only after
  manifest compatibility and HTTP response framing checks pass.

## Recommended remediation order

1. Add runtime silicon, flash and partition identity checks.
2. Measure HTTP memory use and test concurrent local-control traffic.
3. Complete fault-injection coverage and a controlled physical-device test
   plan (execution still requires explicit approval).
4. Qualify hardware-backed production anti-rollback, signing trust and key
   rotation/recovery.
5. Deploy and live-test the Worker only after explicit approval.
6. Complete local API authentication, credential protection and onboarding.
7. Finalize LED hardware, power/thermal and manufacturing qualification.

## Current boundaries

- The OTA transport is compiled but not automatically scheduled; the
  power-loss-safe software version journal is implemented.
- The Worker is source only; it has not been deployed.
- No OTA release assets have been published.
- No development signing secret is assumed to exist.
- No production signing key is present in CI.
- No physical flash, eFuse operation or production deployment has occurred.
