# Consolidated remediation architecture

Date: 2026-12-27
Branch: experimental
Status: Phase 1 hardware/partition foundation implemented; runtime manufacturing identity gate added

## 1. Engineering objective

Turn the current Rust prototype into a maintainable consumer product platform. The targets are long service life under continuous 24/7 operation; safe recovery from power interruption, brownouts and network failures; rejection of incompatible firmware; bounded RAM, stack, flash latency and wear; and one canonical source of truth for hardware profiles, partition geometry, release metadata and manufacturing identity.

The 32 audit findings are not 32 independent patches. They are symptoms of a smaller number of cross-cutting design gaps. Remediation addresses root causes in dependency order.

No product deployment, physical flashing, eFuse programming, OTA scheduling, release publication or branch promotion is authorized by this plan.

## 2. Root-cause groups

1. Hardware identity and storage-layout contract: compile-time profile constants, runtime silicon probes, manufacturing board identity, flash geometry and partition table are not yet one immutable verified identity.
2. Persistence and boot transaction correctness: configuration persistence, OTA journal and bootloader OTA selection need explicit atomicity, corruption and reset-recovery rules.
3. End-to-end OTA trust: TLS transport, release immutability, signing-key lifecycle, image validation and boot-time image identity must form one verifiable chain.
4. Device security lifecycle: local API authorization, credential confidentiality, pairing, reset, manufacturing ownership and recovery are not designed as one lifecycle.
5. Qualification evidence: current CI proves selected software paths, not physical flash endurance, power integrity, RF, LED output, thermal behavior or long-term service.
6. Toolchain and provenance consistency: duplicated parsers, mutable CI action references, stale flasher references and inconsistent image-size assumptions create drift.


### Consolidated storage qualification review (2026-12-27)

The final software-hardening batch adds three safeguards beyond the initial map integration:

- Legacy migration distinguishes an entirely erased legacy record from non-erased but undecodable data. A torn/corrupt journal is an error, not an invitation to initialize defaults. A valid old journal slot remains recoverable when its peer is torn.
- Lamp record readback compares power, brightness and scene, not only the generation counter. Persisted credential decoding validates lengths, UTF-8 and zero-filled unused bytes as well as the record generation.
- Firmware map access is guarded across complete load/save transactions so separately constructed FlashConfigStore instances cannot mutate the same sequential-storage map concurrently. Settings save latency is measured and logged, including a session maximum, on actual hardware.

The storage pool occupies 12 of the 16 sectors in lunar_cfg (48 KiB), after two legacy journal sectors and two OTA-state sectors. The existing 3,000-update test exercises every map page and asserts that erase counts remain within two cycles of one another; the GC interruption test cuts each modeled erase/program mutation and checks recovery. These tests validate the software model and adapter path, not a particular flash part's rated endurance or real brownout behavior.

**Endurance is intentionally not certified yet.** The firmware records the JEDEC ID and capacity, but neither identifies the exact flash part nor proves its endurance rating. A JEDEC manufacturer/device ID is not enough to infer a module BOM, retention rating or temperature derating. The lifetime model must use the actual module/flash part number and datasheet, measured erase amplification from the final build, the target write workload and temperature derating. Until the manufacturing BOM is fixed, the requested ten-year/1,000-updates-per-day target remains an acceptance requirement, not a demonstrated result.

**Hardware qualification still required:** verify the flash part and datasheet; measure worst-case save/GC latency, heap/stack high-water marks and temperature; power-cut real hardware through erase/program/commit/migration; validate the module's flash multiwrite behavior; and migrate a real device containing the oldest supported journal format. The 48 KiB map remains on experimental; do not promote it to production until these gates are signed off.


### OTA transaction hardening (2026-12-27)

The OTA journal is schema 2 and stores the signed image length alongside its SHA-256 digest. Schema-1 records remain readable; legacy pending records lack an image length and cannot be digest-confirmed. The two-slot reader distinguishes erased, valid and corrupt records: a valid slot survives a torn peer, while two non-erased invalid slots fail closed instead of resetting the downgrade floor.

On first use of a genuinely erased journal, the confirmed firmware/security floor is seeded from the numeric version and secure-version fields embedded in the running ESP application descriptor. A valid older journal is reconciled upward to the running descriptor only when no candidate is pending; it is never lowered. Release packaging now builds the application descriptor with the same firmware/security version inputs used by the signed manifest.

Boot confirmation is bound to the pending target slot, the running application descriptor's firmware/security versions, and a SHA-256 readback of the actual booted application partition over the exact signed image length. The bootloader is marked valid only after all checks pass and startup health is ready. A factory/previous-slot boot discards orphan pending metadata so rollback does not permanently block recovery. Transient confirmation errors receive a bounded five-second retry.

CI confirmation fixtures seed schema 2 using the actual candidate image digest and length.

Additional OTA emulator qualification covers two persistence boundaries: a factory rollback must clear the orphan pending record before declaring recovery, and a genuinely erased OTA journal must seed its confirmed firmware/security floor from the running application descriptor and retain it across a simulated reboot. This remains emulator evidence; physical brownout and bootloader behavior still require hardware qualification.

## 3. Dependency-ordered remediation

### Phase 0 — Preserve evidence and establish invariants

- Keep the three audit reports immutable and link remediation commits to finding IDs.
- Record the exact partition table, firmware profile, bootloader, Rust toolchain, HAL and bootloader crate versions.
- Keep OTA scheduling disabled, development release publishing manual, Worker undeployed and physical eFuse provisioning fail-closed.
- Diagnose and correct a CI failure before making another remote commit.

Exit: clean baseline, evidence retained, no hidden deployment or provisioning path.

### Phase 1 — One canonical hardware and flash contract

1. Implemented in the current Phase 1 batch: shared `lunar-board-config` typed model with real TOML/CSV parsing. Build tooling and release tooling consume the same model; validation covers duplicate labels, unsupported type/subtype, alignment, overflow, overlaps, profile/storage geometry and OTA slot count/size.
2. Create an immutable runtime identity object populated from actual silicon package/variant/revision and flash JEDEC ID/capacity. esp-hal exposes a JEDEC-derived chip ID and capacity, but its reported page/sector/block geometry is fixed API metadata rather than a fresh geometry probe. Bind the exact flash part/endurance rating to the manufacturing BOM and board revision; do not infer a part number or endurance from capacity alone. Never substitute profile minima for detected values.
3. Treat physical board revision as manufacturing identity, not a compile-time constant. Define how it is provisioned and authenticated. If required identity cannot be established, reject OTA.
4. Implemented in the current Phase 1 batch: startup and every configuration/OTA journal operation validate the actual on-device partition table against generated profile expectations before fixed-offset access. The OTA adapter validates before exposing a target slot. Runtime checks cover JEDEC capacity, labels, raw type/subtype, offsets, lengths, alignment, overlap and flash bounds.
5. Generate or validate build, flashing, runtime and release partition descriptions from the same canonical model. Eliminate duplicated offsets and image-size ceilings.

Exit: shared-parser host tests and runtime partition guard are implemented; emulator fault tests for mismatched, overlapping and truncated on-device tables remain to be added. Physical board revision is deliberately represented as unknown at runtime and is now an explicit OTA blocker. The current profile's revision range is not substituted for a physical measurement. Runtime OTA identity now uses detected silicon variant/revision and the flash JEDEC capacity/ID rather than profile minima. The flash manufacturer's ID is logged for BOM qualification; the exact flash part and endurance rating still require manufacturing BOM confirmation.

### Phase 2 — Persistence redesign and flash-life budget

#### 2.1 Separate persistence domains

- Lamp preferences: power, brightness and scene. RAM is authoritative during interaction; persistence is coalesced.
- Network credentials: low-frequency, security-sensitive data with explicit provisioning, replacement, erasure and encryption policy. Do not rewrite credentials when lamp preferences change.
- OTA transaction state: low-frequency security-critical state with independent storage and conservative recovery. Settings updates must never erase it.
- Security/manufacturing identity: immutable or monotonic records with a separately specified lifecycle.

#### 2.2 Storage backend selection

The current two-sector alternating settings journal erases a sector for every changed settings snapshot. It is safer than in-place overwrite but does not distribute wear broadly.

Evaluate in this order:

1. Implemented as a prototype and wired into `experimental`: exact-pinned `sequential-storage 8.0.2`, no_std Map over twelve 4 KiB pages (48 KiB). Lamp preferences and Wi-Fi credentials are independent two-slot generations with commit records; a migration marker is written only after both domains pass readback. Lamp-only changes do not append new credential records.
2. Implemented bounded `FlashRegion` adapter over esp-hal 1.3: relative offsets, 4-byte read/write alignment, 4 KiB erase alignment, overflow/capacity checks, and 256-byte word staging. The adapter's async trait methods are immediate wrappers around blocking flash calls. The map future is driven to completion synchronously so it cannot be cancelled between flash mutations. The shared flash lock serializes individual operations; a transaction-wide lock is still required before settings writes and OTA operations may run concurrently.
3. Layout: legacy settings journal at `0x380000–0x382000` is retained read-only; OTA journal remains separate at `0x382000–0x384000`; the new map owns `0x384000–0x390000`. Runtime partition-table validation runs before map access. Migration retries safely after reset until the final marker is committed. A genuinely blank device remains unprovisioned: defaults are not written during boot; the first complete settings save initializes the map.
4. Host tests exercise migration and update power cuts plus erase distribution across all twelve pages during 3,000 lamp updates. CI also builds the adapter and boots the emulator. These are software-model results, not physical endurance evidence.
5. Remaining gates: verify the exact flash part and endurance rating from the BOM; measure RAM/stack and worst-case map latency; run physical power-cut/brownout tests across every erase/program/commit boundary; verify multiwrite semantics on the actual flash; and test migration from real legacy device data. Keep the old journal until these pass. The on-flash format is library-version-sensitive, so any sequential-storage upgrade requires explicit migration review and fixtures.

The selected engine sits behind a small project-owned interface. Its payload has a project-owned schema version and migration path. Library format upgrades must never silently invalidate customer configuration.

Implementation review follow-up (2026-12-27): the adapter now rejects unsupported lamp scene values and non-canonical credential records (invalid UTF-8, out-of-range lengths, or nonzero unused credential bytes). A damaged or unreadable committed map fails closed rather than silently loading the pre-migration journal, which may be stale. Host interruption tests now cover both lamp updates and credential replacement; the credential test proves that a reset exposes either the complete old pair or the complete new pair. CI run 52119412429 passed the host tests, classic ESP32 build, real-HAL emulator storage exercise, OTA rollback checks and development flashing-package publication. This remains software evidence only; physical brownout and endurance qualification are outstanding.

#### 2.3 Persistence policy

Immediate wear mitigation is implemented in the control server: one-second quiet-window debounce, skip when the final state equals the last durable snapshot, and retry failed saves after five seconds. The accept future remains alive while the timer runs. This reduces write frequency but does not replace the wear-levelled map.
- Lamp controls update RAM immediately.
- Debounce/coalesce repeated slider and scene changes; persist after a quiet interval, with a bounded maximum dirty interval.
- Persist credential provisioning/replacement as an explicit transaction, not through the lamp-preference path.
- Persist OTA/security transitions immediately with readback and strict recovery semantics.
- Report persistence failure accurately. Never return success while only RAM state changed.
- On reboot, recover the last fully committed snapshot; an incomplete newest record must not hide the last valid record.
- Never interpret corrupt or unsupported persistent data as genuinely blank when that could reset an OTA downgrade floor or erase identity.

The debounce and maximum dirty intervals will be selected from UX requirements and power-loss tests. Document the maximum recent lamp preference changes that can be lost on sudden unplugging.

#### 2.4 Endurance budget and acceptance

Identify the actual flash manufacturer, part number, rated erase endurance, retention, temperature derating and erase geometry for every manufacturing profile. Do not assume all 4 MiB ESP32 modules use the same flash.

For each region calculate:

    estimated_years = (usable_sectors * rated_erase_cycles * committed_records_per_sector)
                      / (writes_per_day * 365 * write_amplification)

Use conservative measured values, not ideal append-only arithmetic. Include garbage-collection copying, metadata, failed writes, power interruptions, high temperature and sector reserve. Publish assumptions and margin.

Initial design target: at least 10 years under a deliberately abusive 1,000 preference changes/day workload, with substantial margin beyond expected normal use. Calculation alone is insufficient: validate with instrumented erase counters, accelerated host/emulator tests and long-duration hardware testing after hardware qualification is approved.

Exit: storage backend decision record; property/fault-injection tests for every program/erase/commit interruption; erase-count distribution tests; no settings-sector hotspot; quantified lifetime report; migration from the existing journal without losing valid user configuration or OTA floor.

### Phase 3 — OTA transaction and boot reconciliation

- Seed the confirmed firmware/security floor from the actual running image descriptor when migrating from blank/legacy journal state. Do not assume version zero on a previously provisioned device.
- Distinguish fully erased, valid, torn, corrupt, unsupported-version and I/O-error journal states. Corrupt state fails closed for downgrade-sensitive operations.
- Model journal and bootloader OTA selection as one recoverable state machine. Enumerate reset points before/after pending-state commit, otadata update, first candidate boot, image validation, mark-valid and confirmed-floor commit.
- Reconcile factory boot with orphan pending metadata; never block recovery merely because a pending record exists.
- Bind pending state to image digest, image size, firmware/security versions, target slot and release identity. At boot, verify the actual running app descriptor and digest/identity before promoting the floor.
- Make confirmation retryable after transient errors; do not set a one-shot attempted flag before success.
- Verify bootloader semantics against the exact pinned ESP-IDF bootloader source and test oracle.

Exit: deterministic state-machine model; exhaustive power-cut injection at every flash and boot-selection boundary; differential bootability tests against the pinned Espressif bootloader; emulator tests for factory/orphan-pending, wrong digest, wrong slot, mark-valid-before-journal and repeated confirmation.

### Phase 4 — Verified GitHub Release OTA transport

- Use direct GitHub Releases HTTPS; Cloudflare must not be a required OTA dependency.
- TLS validates certificate chain and hostname, uses SNI and has a defensible trusted-time bootstrap. No trust-all mode, disabled certificate verification or HTTP downgrade.
- Define a strict redirect policy for known GitHub release/asset hosts. Validate every redirect target before following it.
- Stream with fixed buffers and explicit total-size, timeout, framing and retry limits. Handle DNS, TLS, redirect, disconnect, truncated body and flash failures without activating a partial image.
- Keep Ed25519 manifest verification as the firmware authenticity authority independent of TLS.
- Publish immutable release identities and immutable asset names. Do not overwrite a mutable dev-latest image/manifest pair in place; a reader must never observe a manifest/image race.
- Replace the current CI rule that rejects TLS dependencies with semantic checks that require verified TLS properties and reject insecure configurations.
- Keep Worker source and old path until direct transport is proven; remove the old dependency only after explicit qualification. No deployment or OTA scheduling is implied.

Exit: adversarial TLS and redirect tests, trusted-time failure tests, bounded-memory measurement, release immutability tests and complete download-to-boot emulator/fault-injection suite.

### Phase 5 — Device security lifecycle

- Design local API authentication and authorization before expanding the control surface. Read-only operations must be read-only; state changes use appropriate methods and enforce origin/CSRF/replay policy.
- Make credential changes transactional and keep network credentials out of unrelated lamp-preference writes.
- Select and document credential protection at rest, key derivation/provisioning, device identity, ownership/pairing, factory reset and secure erasure. Do not claim flash encryption until exact hardware and manufacturing process are qualified.
- Define production signing key hierarchy, offline custody, key IDs, overlap/rotation, revocation and compromised-key recovery. Development keys must never be accepted as production trust.
- Define Secure Boot v2, flash encryption and anti-rollback as a complete manufacturing and recovery design. Physical eFuse actions remain disabled until separate explicit approval and a validated procedure.

Exit: threat model, protocol tests, credential lifecycle tests, recovery procedure and production key-management design review.

### Phase 6 — Product health, power and hardware qualification

- Startup health represents actual service readiness, not task creation. Require network association/IP as appropriate, control-plane readiness, real LED driver initialization and output diagnostics.
- Select and qualify the warm-white LED strip/driver electrical interface; keep the driver abstraction adaptable until hardware is frozen.
- Measure continuous 24/7 power, Wi-Fi duty cycle, reconnect behavior, temperature at worst-case brightness/ambient, brownout behavior and flash operation under supply disturbances.
- Avoid permanent Wi-Fi association assumptions until measured requirements justify the trade-off. Design radio policy around local-control responsiveness, remote reachability and thermal/power evidence.
- Define manufacturing identity provisioning, factory test, board revision tracking, recovery and final test for every approved profile.

Exit: documented environmental and power envelope; long-duration soak tests; thermal and brownout qualification; real LED health criteria; per-board manufacturing and recovery evidence.

### Phase 7 — Supply chain and operator tooling

- Pin third-party GitHub Actions to immutable full commit SHAs; pin toolchains and record versions/checksums.
- Use one shared typed profile/partition model in build and release tooling.
- Make the flasher consume artifacts from the selected branch/run and validate source commit, board profile, bootloader, partition table and image hashes. Remove stale branch/artifact constants.
- Bind factory and OTA package provenance to source commit, workflow run, toolchain, board profile, bootloader and SHA-256 hashes.
- Generate image-size limits from validated target partition capacity, not duplicated constants.

Exit: CI rejects mutable action references and profile drift; package provenance verification tests pass; operator flasher selects only validated current artifacts.

## 4. Storage wear: concrete engineering position

The current code writes flash on every successful lamp-state change. A two-slot alternating journal means each of its two sectors is erased roughly once every two saves. With a nominal 100,000-cycle flash rating, that is only about 200,000 total settings saves across the pair before either sector reaches that nominal count. At 100 saves/day this idealized budget is about 5.5 years; at 1,000/day about 200 days. This is a simplified illustration, not a measured lifetime or a claim about the unidentified flash part.

The correct fix is layered:
1. Avoid writing every slider event: coalesce state changes.
2. Avoid coupling credentials to brightness/scene updates.
3. Use an append-oriented, wear-levelled storage engine over multiple erase sectors.
4. Keep OTA/security journals physically independent from preferences.
5. Count erases and calculate a conservative service-life budget from the actual flash datasheet.
6. Test power loss during every write/garbage-collection phase and prove the previous committed state survives.

For the current 64 KiB lunar_cfg partition (16 × 4 KiB sectors), investigate a layout that gives preferences a multi-sector wear-levelled pool, credentials a separate low-frequency area, OTA state its own independent sectors, and leaves reserved migration/recovery capacity. Do not change offsets until runtime partition validation and backward-compatible migration are implemented.

## 5. Research and reference material

- Espressif ESP32-WROOM-32 datasheet, flash specifications: https://www.espressif.com/sites/default/files/documentation/esp32-wroom-32_datasheet_en.pdf
- ESP-IDF NVS design, atomic updates and configuration guidance: https://docs.espressif.com/projects/esp-idf/en/latest/esp32/api-reference/storage/nvs_flash.html
- ESP-IDF wear-levelling API and power-loss trade-offs: https://docs.espressif.com/projects/esp-idf/en/latest/esp32/api-reference/storage/wear-levelling.html
- Rust sequential-storage documentation: https://docs.rs/sequential-storage/latest/sequential_storage/
- Embassy ekv design and limitations: https://docs.embassy.dev/ekv/1.0.0/default/index.html

Research conclusion: Espressif documents built-in NVS wear levelling and atomic updates for small, relatively stable configuration; its wear-levelling layer documents power-loss trade-offs for smaller logical sectors. Rust sequential-storage is a plausible fit, but it is not a drop-in: its current implementation consumes embedded-storage-async, while esp-hal 1.3 Flash is blocking and implements neither embedded-storage nor embedded-storage-async. A narrow adapter must be proven and tested. Its format-versioning and future-cancellation caveats must also be addressed. Embassy ekv provides stronger transactional semantics but is aimed at larger key sets and currently documents an unstable on-flash format and integration limitations. No backend is accepted until it passes adapter, memory, power-cut and endurance tests.

## 6. Global acceptance rules

- No unsafe TLS fallback or weakened signature checks to make a test pass.
- No silent data reset when persistent data is corrupt or from an unsupported version.
- No flash writes before actual geometry and partition ownership are verified.
- No unbounded allocation, buffering, retries or background work.
- No user-visible success response when persistence failed.
- Every persistent format change has an explicit migration and rollback policy.
- Every OTA state transition has a reset-point test.
- Every storage region has an erase-budget calculation and observable erase counters in test builds.
- CI success is necessary but not sufficient for physical qualification.
- Never flash, deploy, burn eFuses, schedule OTA, publish a production release or promote branches without explicit approval.

## 7. Immediate implementation sequence

1. Land this plan and link it from the technical-debt register.
2. Build the canonical typed profile/partition contract and runtime geometry validation.
3. Prototype and benchmark the pinned sequential-storage adapter against the existing flash implementation using the same fault-injection harness. Do not migrate live storage yet.
4. Define versioned persistence domains and migration from the current journal.
5. Define OTA state-machine recovery tests before changing boot-confirmation behavior.
6. Implement only after foundation acceptance criteria are met; batch related changes and monitor CI to completion after each coherent commit.
