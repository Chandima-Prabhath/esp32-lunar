# Engineering audit — Pass 3: independent challenge and production readiness

- Date: 2026-12-27
- Branch reviewed: `experimental`
- Reviewed commit: `66d0ef0d4bd24ae2fe7c8440e1e1c0f5d416fc3b`
- Scope: independent challenge of Pass 1 and Pass 2 conclusions, identity/compatibility enforcement, release-tool parity, CI evidence, test quality and production-readiness boundaries.
- Status: third and final audit pass. Consolidation and remediation planning may now begin; this report does not authorize implementation actions with external or irreversible effects.

This pass deliberately re-tested the assumptions behind earlier reports. It reviewed startup identity checks, the actual identity passed into OTA preflight, manifest parsing/signing, ESP image validation, bootloader/partition profiles, release packaging, CI publishing and readiness documentation.

## Findings

### P3-001 — OTA compatibility identity substitutes profile minima for detected silicon and board revisions

- Severity: **High / production compatibility blocker**
- Evidence: `firmware/rust/src/platform/board.rs`, `verify_runtime_identity`; `firmware/rust/src/platform/ota.rs`, `prototype_identity`; `firmware/rust/boards/profiles/esp32-prototype.toml`.
- Startup reads the actual chip package and silicon revision and rejects values outside the selected profile. However, the result is only logged; `prototype_identity` later fills OTA identity with `MCU_REVISION_MIN` and `HARDWARE_REVISION_MIN`, not the detected silicon revision or a device-specific hardware revision. The current profile pins each range to a single value, masking the distinction.
- If a future profile admits a range of silicon revisions, OTA compatibility reports the minimum for every device in that range. Hardware revision is more fundamental: no physical board-revision source is read, so two board revisions sharing the same firmware profile cannot be distinguished.
- Required direction: create one immutable runtime identity object from actual probes and validated manufacturing identity, pass it unchanged into OTA preflight, and fail closed when a required hardware revision cannot be authenticated. Test boundary devices at min, max and out-of-range values.

### P3-002 — OTA confirmation lacks end-to-end image identity binding at the boot boundary

- Severity: **High**
- Evidence: `firmware/rust/src/storage.rs`, `confirm_pending_ota`; `firmware/rust/crates/lunar-core/src/ota.rs`, `PendingOta`.
- Download-time digest and readback verification are strong, but confirmation accepts a booted OTA slot based on slot subtype and promotes pending version/security values without checking the running app descriptor or pending digest against the booted image.
- Required direction: bind the pending record to a runtime-readable app identity and verify it before bootloader validity and software-floor promotion. Keep rollback available until all checks and durable commits complete.

### P3-003 — Custom ESP image parser is used as both producer gate and device gate without an independent oracle

- Severity: **Medium / release qualification blocker**
- Evidence: `firmware/rust/crates/lunar-core/src/ota/esp_image.rs`; `firmware/rust/tools/release/src/main.rs`; `.github/workflows/rust-firmware.yml`.
- The same custom parser validates release images on the host and candidate images on the device. Its checks do not establish every bootloader-specific load-address range, segment overlap rule, executable entry-point constraint or header configuration rule. Emulator boot/rollback tests do not independently prove that the parser accepts exactly the images the production ESP-IDF bootloader will accept.
- Required direction: differential-test against the exact pinned ESP-IDF bootloader/image tooling for every supported chip profile. Add malformed fixtures for segment overlap, forbidden memory ranges, invalid entry point, header flags, checksum/hash and boundary lengths.

### P3-004 — CI's TLS dependency guard enforces the current HTTP implementation rather than the approved target architecture

- Severity: **High / architecture drift risk**
- Evidence: `.github/workflows/rust-firmware.yml`, `Enforce certificate-independent OTA dependency graph`; `firmware/rust/src/platform/ota_transport.rs`.
- The workflow fails if TLS libraries or `HttpTlsClient` appear in the firmware graph. That guard was introduced to prevent trust-all TLS returning, but the agreed target is properly verified HTTPS to public GitHub Releases. The current guard would reject the correct future implementation just as it rejects trust-all TLS.
- Required direction: replace this guard during the HTTPS architecture change with tests requiring certificate-chain validation, hostname verification, SNI and strict redirect allowlisting, and rejecting insecure TLS modes, HTTP fallback and disabled verification. Inspect configured behavior, not merely dependency names.

### P3-005 — Emulator evidence does not cover the most dangerous persistent-state and boot-selection interleavings

- Severity: **High**
- Evidence: `.github/workflows/rust-firmware.yml`, emulator rollback steps; `firmware/rust/src/storage.rs`; `firmware/rust/src/platform/ota.rs`.
- CI demonstrates that an unconfirmed candidate rolls back and a healthy candidate stays confirmed. It does not demonstrate all interrupted transitions between candidate verification, pending-journal commit, boot-selection update, first boot, bootloader mark-valid and version-floor commit. It does not cover an orphaned pending journal while still booting factory firmware, or reset after mark-valid but before the journal floor is committed.
- Required direction: model the OTA journal and bootloader state as one explicit state machine and inject reset/failure at every persistent operation. Assert each state recovers to safe retry, rollback or confirmed state without downgrade acceptance or permanent OTA blockage.

### P3-006 — Workflow actions and toolchain installers are not uniformly pinned to immutable revisions

- Severity: **Medium / supply-chain hardening**
- Evidence: `.github/workflows/rust-firmware.yml`, references to `actions/checkout@v4`, `actions/cache@v4` and `esp-rs/xtensa-toolchain@v1.5`.
- The bootloader-builder source is pinned to a commit, but common workflow actions and the Xtensa installer are referenced by mutable tags. A tag move or compromised upstream release could change trusted build behavior without a source change here.
- Required direction: pin third-party actions to reviewed full commit SHAs, retain human-readable version comments, and define deliberate updates. Record toolchain and bootloader provenance in package metadata.

### P3-007 — Board-profile parsing and build validation are duplicated and can diverge

- Severity: **Medium**
- Evidence: `firmware/rust/build.rs`; `firmware/rust/tools/release/src/main.rs`.
- Build script and release packager each implement independent line-scanning parsers for the same TOML profile. The build script also has its own CSV partition parser. Current profiles are flat and validated, but the consumers can interpret future syntax, duplicate keys or new fields differently.
- Required direction: use one typed schema/parser shared by build and release tooling, and one canonical partition-table validation implementation. Reject unknown/duplicate fields rather than silently choosing one interpretation.

## Independent challenge of prior findings

The following earlier conclusions remain supported:

- Pass 1 P1-001/P1-002: unauthenticated mutating local control and plaintext Wi-Fi credentials remain production blockers.
- Pass 1 P1-003: current OTA is plain HTTP to the Cloudflare Worker, not the desired GitHub verified-HTTPS architecture.
- Pass 1 P1-004/P1-005: journal corruption/erasure and missing running-firmware baseline can reset the software downgrade floor.
- Pass 1 P1-006: build-time profile checks and chip/flash probes do not validate installed runtime partition geometry before fixed-offset writes.
- Pass 1 P1-009: operator flasher points at retired branch/artifact names.
- Pass 1 P1-013: alternating-sector erase wear scales with persisted user changes and needs a measured lifetime budget.
- Pass 2 P2-001: power loss after staging the pending journal but before boot selection can leave an orphaned pending record while factory firmware remains booted; current OTA entry point blocks on any pending record.
- Pass 2 P2-003: mutable multi-asset release publication can produce a temporary manifest/image mismatch; immutable versioned release identity is safer.
- Pass 2 P2-006/P2-007/P2-008: signing-key recovery, GitHub HTTPS trust/time/redirect policy and manufacturing security architecture remain unimplemented.
- Pass 2 P2-009: custom image validation needs independent differential qualification against the exact Espressif bootloader.

## CI evidence and limits

- Pass 2 documentation commit `66d0ef0d4bd24ae2fe7c8440e1e1c0f5d416fc3b` completed CI run **52107594584** successfully.
- Classic ESP32 test/build/validation passed.
- Development flashing-package publication passed. The signed development OTA release job was skipped; this was not a production release or OTA deployment.
- The S3 portability build was not run in that workflow; it remains emulator-only and is not manufacturing-qualified.
- CI is software evidence, not proof of physical flash endurance, radio/thermal behavior, real GitHub HTTPS interoperability, Secure Boot/eFuse provisioning, customer onboarding or production LED operation.

## Audit conclusion

The reviews converge on six architectural root causes:

1. No single trusted device identity and storage-layout contract connects manufacturing identity, runtime probes, partition geometry and OTA compatibility.
2. OTA persistence and bootloader selection are treated as adjacent operations, not one recoverable state machine.
3. Transport, signing trust and release provenance are not yet a production-grade end-to-end trust chain.
4. Customer control and credential handling lack a coherent device security lifecycle.
5. Current health and emulator checks establish software milestones, not complete product qualification.
6. Build, release and CI tooling duplicate profile, image and provenance assumptions.

The next step is a consolidated remediation architecture and dependency-ordered plan. Fixes should be grouped by root cause, with host tests and fault injection added before hardware-facing changes. No production key migration, OTA scheduling, hardware flashing, eFuse programming, deployment or branch promotion is authorized by this audit.
