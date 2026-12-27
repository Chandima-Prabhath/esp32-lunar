# Engineering audit — Pass 1: implementation correctness

- Date: 2026-12-27
- Branch reviewed: `experimental`
- Reviewed commit: `d849cf603929150b4dc4f8c7f87144543a0cf2aa`
- Scope: source-level correctness, state transitions, error paths, bounds, persistence, release tooling, CI/flashing workflow.
- Status: first-pass findings only; Pass 2 (system architecture/security/failure analysis) and Pass 3 (independent challenge/production readiness) remain outstanding.

This report records observations, not a remediation approval. No firmware, transport, storage, or runtime behavior was changed as part of this review. Findings are intentionally not marked resolved until a fix is implemented and its regression evidence is available.

## Severity

- **Critical:** immediate product safety, data integrity, or fleet-wide compromise.
- **High:** can cause unauthorized control, downgrade, incorrect firmware selection, or persistent recovery failure.
- **Medium:** likely functional/reliability defect or material future maintenance risk.
- **Low:** bounded edge case or maintainability issue.

## Findings

### P1-001 — Local control API has no authentication and mutates state through GET

- Severity: **High**
- Evidence: `firmware/rust/src/control.rs`, `request_path`, `handle_path`, `server`.
- The server listens on TCP port 80 and exposes power, brightness and scene-changing GET paths. There is no pairing, authentication, authorization, request origin validation, or CSRF defense.
- Any client able to reach the lamp's LAN address can change its state. Browser-originated cross-site GET requests may also trigger state changes when the browser can reach the device.
- Required direction: design authenticated local control and a safe pairing/credential lifecycle. Do not bolt a password onto the current GET routes without addressing CSRF, replay, and credential provisioning.

### P1-002 — Wi-Fi credentials are stored in plaintext and retained in long-lived RAM

- Severity: **High**
- Evidence: `firmware/rust/crates/lunar-core/src/lib.rs` (`DeviceConfig`, `encode_config`), `firmware/rust/src/storage.rs`, `firmware/rust/src/main.rs`, `firmware/rust/src/platform/network.rs`.
- The settings record stores the SSID and password directly in flash. The serial input buffers are wiped, but the populated `DeviceConfig` is retained and moved into the control server task; the password remains in its arrays.
- This is not an acceptable final credential-protection model for a customer device. Flash encryption, secure boot, reset semantics, RAM lifetime, and credential replacement need a coherent threat model.
- Required direction: design the manufacturing/security foundation and credential lifecycle together; avoid ad-hoc application-layer encryption with a key stored beside the ciphertext.

### P1-003 — Active OTA transport does not match the intended GitHub HTTPS delivery architecture

- Severity: **High / release blocker**
- Evidence: `firmware/rust/src/platform/ota_transport.rs`, `firmware/rust/Cargo.toml`, `docs/OTA_PROTOCOL_CONSOLIDATION.md`, `docs/OTA_SECURITY.md`.
- The current active transport resolves a Cloudflare Worker hostname and opens TCP port 80. The firmware has no TLS implementation. This is not the agreed long-term architecture now that public GitHub Releases are the intended origin.
- The signed manifest remains valuable and must remain the firmware-authenticity authority, but it does not make unauthenticated transport a substitute for the desired GitHub HTTPS connection.
- Required direction: after all three audit passes, design a verified HTTPS transport to public GitHub release assets, including certificate validation, hostname/SNI checks, time bootstrap, redirect policy and bounded streaming. No trust-all TLS and no silent downgrade.

### P1-004 — Invalid OTA version-journal slots can be mistaken for a pristine device

- Severity: **High**
- Evidence: `firmware/rust/src/storage.rs`, `read_ota_state_slot`, `newest_ota_state`, `load_ota_state`.
- A slot with a missing commit marker or an undecodable/CRC-invalid payload returns `None`. If both slots return `None`, `load_ota_state` silently returns `OtaVersionState::empty()`.
- The implementation does not distinguish a genuinely erased journal from two damaged, unsupported or corrupted journal records. In the latter case the confirmed firmware/security floor silently resets to zero, potentially allowing replay of an older correctly signed release.
- Required direction: explicitly model erased, valid, torn-write and corrupt/unsupported states. Preserve recovery from a single interrupted write while failing closed when no trustworthy floor can be recovered.

### P1-005 — OTA downgrade floor is not initialized from the running firmware

- Severity: **High**
- Evidence: `firmware/rust/src/platform/ota.rs`, `check_and_install`; `firmware/rust/crates/lunar-core/src/ota.rs`, `preflight`.
- `check_and_install` uses `confirmed_firmware_version()` from the persistent OTA journal as `DeviceIdentity.current_version`. A blank journal starts at zero, and there is no visible initialization of that floor from the currently running image's actual version.
- Consequently, a device whose journal is blank or lost can accept any positive version signed by the trusted key, even if that release is older than the firmware already running.
- Required direction: define a trusted initial baseline and reconcile the running image descriptor, pending record and persistent floor. Test first-install, journal-loss and rollback cases explicitly.

### P1-006 — Runtime partition geometry is not checked before fixed-offset configuration writes

- Severity: **High**
- Evidence: `firmware/rust/src/storage.rs`; `firmware/rust/build.rs`; `firmware/rust/src/platform/ota.rs`.
- Build-time validation checks the selected CSV against the selected TOML profile. Runtime identity checks chip variant, silicon revision and flash capacity, but the configuration store writes to profile-derived absolute offsets without validating that the partition table physically installed on the device matches the profile.
- A device with the expected chip and flash size but a different partition table could have its unrelated data erased or overwritten. OTA discovers app partitions at runtime, but that does not validate the configuration/NVS partition geometry.
- Required direction: validate the actual partition table and all reserved regions against a canonical profile before any configuration or OTA journal write. Refuse writes on any mismatch.

### P1-007 — Settings persistence failure is still reported to the client as success

- Severity: **Medium**
- Evidence: `firmware/rust/src/control.rs`, `server`.
- When a control request changes state, the server updates the atomic runtime state and attempts `store.save()`. If persistence fails, it only logs a message; the HTTP status remains `200 OK` and the JSON response reports the new state.
- The lamp can therefore appear successfully configured while the setting will disappear on reboot.
- Required direction: define explicit runtime-vs-persisted semantics. Return a failure status or roll back the in-memory state; do not report durable success when the flash journal did not commit.

### P1-008 — OTA confirmation is attempted only once per boot

- Severity: **Medium**
- Evidence: `firmware/rust/src/control.rs`, `maybe_confirm_pending_ota`.
- The `attempted` flag is set before `confirm_pending_ota()`. A transient flash/otadata error therefore prevents any retry for the remainder of that boot.
- The image remains unconfirmed and may roll back on a later reset even if the underlying error was transient.
- Required direction: make confirmation idempotent and retryable with bounded backoff while preserving rollback safety. Include failures at each bootloader-state and journal-commit boundary in tests.

### P1-009 — Operator flasher still selects the retired Rust branch

- Severity: **High**
- Evidence: `firmware/rust/flash-latest-linux.sh`.
- The script selects `experiment/rust-esp32` as its build branch and downloads artifacts from `rust-esp32-artifacts`. It does not select the current `experimental` branch. CI verifies the workflow filename but does not verify these branch constants.
- An operator following the script's “latest successful” message may flash a stale/recovery build rather than the active engineering build.
- Required direction: align the flasher with the intended branch/artifact lifecycle, bind downloaded artifacts to the exact successful workflow run and commit, and add CI assertions for the branch and artifact provenance. Keep flashing itself an explicit operator action.

### P1-010 — Release relay image limit is tied to the old slot geometry

- Severity: **Medium**
- Evidence: `relay/worker.js` (`MAX_IMAGE_SIZE = 0x120000`), `firmware/rust/boards/partitions/esp32-4mb-antirollback-candidate.csv`, `firmware/rust/boards/profiles/esp32-prototype.toml`.
- The current prototype OTA slot is 0x120000 bytes, matching the Worker limit. The candidate anti-rollback layout grows each OTA slot to 0x1B0000, but the Worker would still reject any image above 0x120000.
- This is a cross-component configuration drift that will silently block valid future profile builds.
- Required direction: derive delivery limits from the same release/profile contract or validate all limits centrally in CI. Do not maintain independent hard-coded size ceilings.

### P1-011 — Documentation gives mutually incompatible descriptions of OTA transport

- Severity: **Medium**
- Evidence: `docs/PRODUCTION_READINESS.md`, `docs/TECH_DEBT.md`, `docs/OTA_ARCHITECTURE.md`, `docs/OTA_SECURITY.md`, `docs/OTA_PROTOCOL_CONSOLIDATION.md`.
- The production checklist still claims TLS 1.3 with certificate verification disabled, while other documents describe plain HTTP. This makes it possible for reviewers and operators to approve a design that is not the code actually built.
- Required direction: after the transport decision is finalized, define one canonical architecture/status document and have the other checklists link to it. CI should catch stale security/transport claims where practical.

### P1-012 — Release tool's board-profile parser is not a TOML parser

- Severity: **Low / maintainability**
- Evidence: `firmware/rust/tools/release/src/main.rs`, `profile_value`, `profile_number`.
- The release tool searches flat lines for a key and strips quotes; it does not understand TOML sections, duplicate keys, escaped strings or typed values. Current profiles are flat, so this is not necessarily an immediate defect, but the parser silently becomes ambiguous as soon as profiles gain structure.
- Required direction: use a real TOML parser and a shared typed profile schema, or deliberately constrain and validate a simpler format.

### P1-013 — Settings journal erase wear scales directly with user control changes

- Severity: **Medium / needs qualification**
- Evidence: `firmware/rust/src/storage.rs`, `save`, `save_ota_state`; `firmware/rust/src/control.rs`, `server`.
- Every persisted state change alternates between two 4 KiB settings slots and erases the inactive slot. There is no wear-leveling or write-coalescing policy. This makes flash erase endurance proportional to customer interactions.
- Required direction: calculate expected lifetime against the actual flash part's erase-endurance specification; then choose coalescing, a wear-levelled storage design or another durable settings strategy. Avoid writing on every transient UI movement.

### P1-014 — Portable OTA helper does not prove source EOF after the signed image length

- Severity: **Low / test-contract gap**
- Evidence: `firmware/rust/crates/lunar-core/src/ota.rs`, `install`.
- The helper reads only until the signed image length has arrived and then finishes. It never performs a final source read to prove EOF, so trailing bytes are not detected despite the `SourceHasTrailingData` error and comments implying exact source validation.
- The production streaming transport uses HTTP framing, so this is primarily a helper-contract and test gap, but the generic installer should have unambiguous exact-length semantics.
- Required direction: define whether the source contract is exactly-length or length-delimited; enforce that contract and add a trailing-data test.

### P1-015 — Control API persistence and transport paths have very limited direct tests

- Severity: **Medium**
- Evidence: `firmware/rust/src/control.rs` tests cover only decimal parsing and a basic request-path example. The platform storage adapter and active network OTA transport have no dedicated host-side mocked integration suite in the current test layout.
- Core transaction tests are useful, but they do not exercise HTTP framing, connection interruption, storage journal recovery or the actual platform adapter behavior.
- Required direction: create test seams around request parsing, persistence, transport and platform flash operations. Build deterministic fault-injection tests before enabling OTA scheduling.

## Pass 1 coverage and limitations

Reviewed the active source tree, including:

- firmware entry point, board profile/build generation, Wi-Fi/network tasks and local control server;
- configuration and OTA flash adapters and journals;
- portable manifest, image validation and OTA transaction logic;
- release packaging tool, Worker relay and its tests;
- CI workflow, operator flashing scripts and existing technical-debt/production-readiness documents.

The review was source-based. No physical device, real release asset, live OTA origin, or flash-part endurance test was exercised. Pass 2 must independently analyze the threat model, bootloader/partition interactions, certificate/time bootstrap for GitHub HTTPS, manufacturing trust, recovery and 24/7 operation. Pass 3 must challenge both earlier reports and inspect remaining test/CI blind spots.

## Remediation policy

Do not patch each row independently as it is discovered. After all three passes:

1. merge duplicates and identify root causes;
2. map dependencies and choose a target architecture;
3. group related fixes into coherent changes;
4. add regression/fault-injection tests before or alongside implementation;
5. update the technical-debt register and architecture docs from verified results;
6. monitor CI to completion after each coherent remote commit.

The GitHub HTTPS OTA design is a target requirement, not permission to deploy or enable OTA. No hardware flashing, deployment, eFuse programming or production promotion is authorized by this audit.
