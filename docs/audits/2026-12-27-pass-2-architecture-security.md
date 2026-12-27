# Engineering audit — Pass 2: architecture, security and failure analysis

- Date: 2026-12-27
- Branch reviewed: `experimental`
- Reviewed commit: `2754ed746aa3c81cd2955f6d3095c4bf1ce5524d`
- Scope: cross-component trust boundaries, OTA/bootloader transaction ordering, persistent state recovery, manufacturing security, network lifecycle, release publication consistency and 24/7 operation.
- Status: second-pass findings only; Pass 3 (independent challenge and production readiness) remains outstanding.

This is an independent architecture and failure-mode review, not a re-listing of Pass 1 implementation defects. Where a concern overlaps Pass 1, this report records only the additional system-level consequence or a distinct failure mode. No product code or runtime behavior was changed.

## Severity

- **Critical:** credible path to fleet compromise, unrecoverable devices or unsafe product behavior.
- **High:** serious security/recovery/release-integrity risk that blocks production.
- **Medium:** material reliability, availability or qualification gap.
- **Low:** bounded resilience or maintainability concern.

## Findings

### P2-001 — Power loss between journal staging and boot selection can strand factory-boot devices

- Severity: **High**
- Evidence: `firmware/rust/crates/lunar-core/src/ota.rs`, `OtaTransaction::finish`; `firmware/rust/src/platform/ota.rs`, `FlashOtaAdapter::before_activate` and `activate`; `firmware/rust/src/storage.rs`, `confirm_pending_ota` and `load_ota_version_state`.
- The transaction persists the pending version record in `before_activate` and only afterwards changes boot selection in `activate`. A power cut between those operations leaves a pending journal entry although the bootloader still selects the factory partition.
- On the next boot, `confirm_pending_ota` returns `Ok(false)` immediately when the booted partition is factory, before reconciling or discarding the pending journal entry. The OTA entry point then refuses to proceed whenever `version_state.pending().is_some()`.
- This creates a recovery deadlock for a device whose first OTA attempt is interrupted in this exact window: the factory firmware remains bootable, but future OTA attempts are blocked by an orphaned pending record.
- Required direction: make the journal/otadata state machine explicitly reconcile factory, OTA-A and OTA-B boot states. Add reset injection immediately before and after journal commit, boot-selection write, and reboot; every state must converge to a safe retry or a confirmed rollback without losing the version floor.

### P2-002 — Boot confirmation trusts the target slot, not the pending image identity

- Severity: **High**
- Evidence: `firmware/rust/crates/lunar-core/src/ota.rs`, `PendingOta.image_sha256` and `OtaVersionState::confirm_pending`; `firmware/rust/src/storage.rs`, `FlashConfigStore::confirm_pending_ota`.
- The pending record persists firmware version, security version, target slot and image SHA-256. Confirmation checks that the bootloader-selected partition maps to the recorded slot, then promotes the recorded versions. It does not compare the running image's descriptor/version or recompute the candidate's digest against the stored `image_sha256`.
- The install path verifies the image before changing boot selection, which is valuable, but the confirmation record's image identity is not actually used at the boot boundary. The system therefore relies on slot identity and bootloader acceptance as the only binding between the pending manifest and the image being confirmed.
- Required direction: define a boot-time candidate identity check that binds the running app descriptor and/or flash contents to the pending record before marking the bootloader image valid and committing the version floor. Keep the check bounded and compatible with rollback; test mismatch and read failure paths.

### P2-003 — Release publication is a mutable multi-asset transaction, not an atomic versioned release

- Severity: **Medium**
- Evidence: `.github/workflows/rust-firmware.yml`, `Publish or update the dev-latest release`; `firmware/rust/src/platform/ota_transport.rs`, separate manifest and image requests.
- The workflow updates a mutable `dev-latest` release by replacing `firmware.bin` and then `manifest.bin`. The manifest-last order avoids the most dangerous mismatch (a new manifest paired with the old image), and the signed digest makes any mismatch fail closed. However, a device can fetch the old manifest, then the release can be updated, then the device can fetch the new image. That device will reject the update and lose availability for that attempt.
- A release tag also does not make the two asset reads an atomic snapshot. This matters more when moving directly to GitHub Releases, where mutable latest/tag URLs are likely to be the delivery path unless deliberately designed otherwise.
- Required direction: publish immutable versioned release assets and make the device resolve one immutable release identity before downloading both objects. If a mutable channel pointer is retained, it should point to a version/tag, not serve the two mutable assets itself. Test publication races and interrupted asset replacement.

### P2-004 — OTA health confirmation is task-start readiness, not proof of customer-facing service

- Severity: **Medium / production qualification blocker**
- Evidence: `firmware/rust/src/platform/health.rs`; `firmware/rust/src/platform/network.rs`; `firmware/rust/src/control.rs`, listener milestone; `firmware/rust/src/main.rs`.
- The current health gate requires the Wi-Fi radio to initialize, the network runner/supervisor/monitor tasks to start, the local listener to enter its accept loop, and the lamp output loop to start. It intentionally does not require association or DHCP, which avoids making firmware confirmation depend on a customer's router or Internet service.
- That is a reasonable distinction for network-independent firmware integrity, but it does not prove that the product's promised Wi-Fi control path is usable. The connection supervisor can be running while association repeatedly fails; the listener can be ready while the device has no usable IP; and the output loop currently drives a simulated model rather than the final LED hardware.
- Required direction: define separate bootloader-confirmation health and product-service qualification criteria. The former should be robust to external infrastructure; the latter must eventually prove the actual LED driver and intended onboarding/control availability. Do not treat the current milestone set as production acceptance evidence.

### P2-005 — Always-on station operation has no measured 24/7 power or thermal policy

- Severity: **Medium**
- Evidence: `firmware/rust/src/platform/network.rs`, persistent connection task and 30-second RSSI monitoring; `firmware/rust/src/main.rs`, network stack lifetime.
- The station controller continuously maintains a Wi-Fi connection and periodically samples/logs RSSI. There is no product-level radio duty-cycle, idle policy, thermal envelope, or measured power budget in the current architecture.
- The product is intended to remain powered continuously. Keeping the radio permanently active may be acceptable, but it is currently an assumption rather than a qualified design decision. Simply adding ad-hoc sleep intervals later could also break inbound local control and OTA availability.
- Required direction: establish an explicit always-on versus duty-cycled connectivity policy from measured current, thermal behavior, latency and control requirements. Model local-control availability and OTA windows together; do not introduce sleep behavior without a product-level state machine.

### P2-006 — Development signing trust is a single embedded anchor with no rotation/recovery protocol

- Severity: **High / production release blocker**
- Evidence: `firmware/rust/crates/lunar-core/src/crypto.rs`, fixed `RELEASE_PUBLIC_KEY`; `firmware/rust/tools/release/src/main.rs`, development seed must match that key; `docs/PRODUCTION_READINESS.md`.
- The release tool intentionally supports development packaging only, but the firmware verifier uses one compiled-in public key. There is no keyring, overlap period, revocation mechanism, staged trust-anchor migration, or recovery route if the signing key is compromised or lost.
- The manifest key ID identifies the one configured key; it does not provide key rotation by itself. Production signing separation and offline custody are already recognized as open, but this pass confirms that the current trust model has no operational recovery path.
- Required direction: design key hierarchy and migration before production: distinct development and production trust domains, versioned keyring metadata, overlap/revocation rules, offline custody, and a recovery path that does not require trusting an update signed only by a compromised key. Do not simply replace the public-key constant during a release.

### P2-007 — GitHub HTTPS transport requires a designed trust-time and redirect state machine

- Severity: **High / OTA release blocker**
- Evidence: current `firmware/rust/src/platform/ota_transport.rs` uses plain TCP port 80 to a fixed Worker host; no TLS or trusted-time service is currently implemented. Target delivery is direct public GitHub Releases.
- Replacing port 80 with a generic TLS client is insufficient. The ESP32 needs a trustworthy time basis for certificate validity, certificate-chain and hostname verification, SNI, and a constrained redirect policy for GitHub's release-asset infrastructure. GitHub release downloads may redirect away from `github.com`; the final host must be validated rather than accepting arbitrary redirects. DNS answers and redirect locations are untrusted inputs.
- The signed manifest remains the firmware authenticity authority, but it does not replace authenticated HTTPS transport or protect the device from denial of service and origin substitution. A trust-all TLS mode or silent HTTP fallback would undermine the requested architecture.
- Required direction: design the complete HTTPS flow before implementation: bounded DNS/redirect handling, explicit allowed hostnames, normal certificate validation, SNI, trusted-time bootstrap and failure behavior, bounded streaming, and no HTTP downgrade. Keep the Ed25519 signature check independent of transport.

### P2-008 — Device security controls are not yet a coherent manufacturing trust boundary

- Severity: **High / production release blocker**
- Evidence: `firmware/rust/src/storage.rs` and `lunar-core/src/lib.rs` persist Wi-Fi credentials in application flash; `firmware/rust/build.rs` deliberately blocks physical eFuse provisioning; `docs/PRODUCTION_READINESS.md`.
- The current fail-closed eFuse policy is correct for development, but the production security boundary is not yet defined end-to-end. Credential confidentiality, Secure Boot, flash encryption, anti-rollback, device identity, debug access, reset/ownership transfer, manufacturing key injection and recovery depend on one another.
- Enabling only flash encryption or adding application-layer encryption with a co-located key would not establish a durable device trust model. Likewise, a software version journal is not resistant to full-flash replacement.
- Required direction: produce one manufacturing security architecture covering Secure Boot, flash encryption, eFuse lifecycle, production trust anchors, credential lifecycle, debug policy, factory provisioning, ownership reset and recovery. Keep physical eFuse burns disabled until that plan and a separately approved procedure exist.

### P2-009 — ESP image validation is not a complete independent bootability proof

- Severity: **Medium**
- Evidence: `firmware/rust/crates/lunar-core/src/ota/esp_image.rs`, `validate`; release packaging calls the same validator.
- The custom validator checks image magic, segment count and bounds, chip ID, revision range, nonzero entry/load addresses, checksum, appended hash and exact image end. It does not independently validate the full set of chip-specific segment address ranges, overlap rules, entry-point membership/executability, or all image-header configuration semantics enforced by the selected Espressif bootloader.
- The bootloader remains the final authority and rollback should protect against an image it refuses to boot. However, using the same custom parser in both release packaging and device-side validation means a parser blind spot is shared rather than independently caught.
- Required direction: compare the validator against the exact ESP-IDF bootloader image-validation rules for every supported chip/profile. Prefer a maintained authoritative parser or add independent differential fixtures generated by Espressif tooling, including malformed segment maps and invalid entry points.

### P2-010 — Release and factory recovery are not yet a single immutable provenance chain

- Severity: **Medium**
- Evidence: `.github/workflows/rust-firmware.yml`, development package publishing; `firmware/rust/flash-latest-linux.sh`; Pass 1 finding P1-009.
- CI builds and validates a package from a commit, then publishes it to a separate mutable artifact branch. The operator flasher currently points at a retired branch/artifact naming scheme. The package includes checksums, but the overall operator path does not yet bind the selected download to a specific successful workflow run, commit, profile and validation evidence.
- This is more than a stale script: manufacturing and recovery need to know exactly which firmware binary, bootloader, partition table and board profile were validated together.
- Required direction: define a signed or otherwise authenticated build-provenance record linking source commit, workflow run, toolchain/dependency lock, board profile, partition table, bootloader and image checksums. Make factory/recovery tooling select an exact validated package, with any "latest" alias only a convenience pointer.

## Pass 2 coverage and limitations

Reviewed the active Rust OTA transaction and platform adapter, persistent journals, bootloader confirmation path, network supervisor, startup health milestones, board identity/profile generation, manifest and image parser, release package tool, Worker/release workflow, production readiness checklist and technical-debt register.

This remains a source-level architecture review. It did not exercise actual brownouts, flash faults, real GitHub redirects, TLS certificate validation, production key custody, Secure Boot/eFuse hardware, radio current, thermal limits, or a physical LED driver. The GitHub HTTPS design is a target architecture and has not been implemented or deployed.

## Remediation policy

Do not patch individual findings while the three-pass audit is still in progress. After Pass 3:

1. consolidate duplicate findings across all passes;
2. model the OTA/journal/bootloader state machine and enumerate every power-loss boundary;
3. define the target trust, manufacturing and transport architecture;
4. group fixes by root cause and add deterministic fault-injection/differential tests;
5. update readiness and debt documents only when behavior is verified;
6. batch coherent remote changes and monitor CI to completion.

No OTA scheduling, hardware flashing, eFuse programming, deployment, production release or branch promotion is authorized by this audit.
