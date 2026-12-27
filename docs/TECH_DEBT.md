# Technical debt and architecture risk register

**Audit baseline:** `29d1e8ef4932d93d90053a30f7c25c4083d3507c`  
**Scope:** active Rust firmware, board profiles, flash/storage, network/control,
OTA, host release tooling and CI. This is a source audit, not hardware
qualification.

Severity: **P0** critical irreversible/security hazard; **P1** production
blocker or likely field/security failure; **P2** substantial reliability or
maintenance risk; **P3** cleanup. "Open" means not yet corrected. Emulator
success is not physical qualification.

## Findings

### TD-001 — OTA is not integrated into the running firmware
- **Severity:** P1 · **Status:** Open
- **Evidence:** `src/platform/ota.rs` contains a flash adapter, but
  `src/main.rs` never invokes it and there is no network image source,
  metadata fetcher or update scheduler. The CI package README says OTA is not
  implemented.
- **Risk:** OTA-looking code and release infrastructure can be mistaken for a
  working device update path.
- **Resolution:** Design and implement a Rust-native end-to-end update system:
  release metadata, transport, installer, activation, recovery and fault tests.

### TD-002 — OTA has multiple protocol/tooling sources of truth
- **Severity:** P1 · **Status:** Partially resolved
- **Evidence:** The protocol exists in Rust
  (`crates/lunar-core/src/ota/protocol.rs`) and Go (`ota/v2`); signing and
  packaging live in `tools/ota`; delivery lives in `relay/worker.js`.
  Go keygen updates `ota/pubkey.go`, while Rust separately embeds the public
  key in `ota/crypto.rs`.
- **Risk:** Wire formats and trust anchors can drift; key rotation can update
  the host but leave devices trusting an old key.
- **Resolution:** Added a canonical single-image Rust manifest, shared Rust
  trust-anchor/crypto module and Rust host package tool. The tool refuses keys
  that do not match firmware. The Go v2 implementation and Worker remain
  temporarily until the new network-to-flash transaction and recovery tests
  pass; then they will be removed together.

### TD-003 — Hardware identity is hardcoded, not derived from the board profile
- **Severity:** P1 · **Status:** Open
- **Evidence:** `prototype_identity` in `src/platform/ota.rs` hardcodes
  product/board/layout IDs, hardware revision, MCU revision, 4 MiB flash and
  bootloader ABI. `board.rs` separately hardcodes profile ID and config
  offset. TOML/JSON profile files are descriptive and do not drive firmware
  constants.
- **Risk:** A new MCU, flash size, board revision or partition map can compile
  while reporting stale identity and accepting an incompatible image.
- **Resolution:** One canonical profile schema; generate compile-time
  constants, partition validation and release metadata from it. Separate
  runtime-detected silicon/flash facts from board facts; unknown hardware
  fails closed before flash modification.

### TD-004 — OTA first-boot confirmation is based on task-start flags
- **Severity:** P1 · **Status:** Open
- **Evidence:** `control::server` calls `confirm_pending_ota` when
  `network::tasks_started()` and control task flags are set. Network flags
  are set at task entry, before Wi-Fi association/DHCP. The control flag is
  set after socket allocation, before serving a request.
- **Risk:** A new image can be marked valid when essential services are not
  actually operational, disabling bootloader rollback.
- **Resolution:** Define explicit health milestones and a bounded confirmation
  state machine; test failed startup, no network, task failure, timeout and
  power loss before confirmation.

### TD-005 — Local control is unauthenticated and state-changing GET
- **Severity:** P1 · **Status:** Open
- **Evidence:** `src/control.rs` exposes power/brightness/scene changes on
  unauthenticated TCP port 80 using GET routes; `src/index.html` invokes
  them using fetch.
- **Risk:** Any LAN peer can control the lamp; browser-originated cross-site
  requests may trigger state changes.
- **Resolution:** Define the headless-device access model, use non-GET
  mutations, validate origin/host and add pairing/authorization and request
  boundary tests.

### TD-006 — Customer Wi-Fi credentials are stored in ordinary flash
- **Severity:** P1 · **Status:** Open
- **Evidence:** `DeviceConfig` serializes SSID/password into the journal;
  the current partition map does not enable encrypted storage. The development
  package README acknowledges plaintext credentials.
- **Risk:** Physical flash extraction/dumps can expose customer credentials.
- **Resolution:** Design and qualify Secure Boot/flash encryption and verify
  the encrypted write path; define reset/reprovisioning. No eFuse operation
  without separate explicit approval.

### TD-007 — Legacy settings migration reads inside the NVS partition
- **Severity:** P1 · **Status:** Open
- **Evidence:** `src/storage.rs` reads a legacy record at `0xA000`; current
  partition CSV declares NVS at `0x9000` with size `0x6000` (through
  `0xF000`).
- **Risk:** Legacy migration and any current/future NVS use overlap the same
  flash region, causing collisions or ambiguous data interpretation.
- **Resolution:** Establish which deployed firmware requires migration.
  Implement a bounded, partition-aware, versioned migration with completion
  marker, or remove it if unsupported. Never treat an unrelated partition as
  a legacy store.

### TD-008 — Board, partition and release geometry is duplicated
- **Severity:** P1 · **Status:** Open
- **Evidence:** Offsets/sizes and IDs appear in CSV, TOML/JSON, Rust constants
  and Go release profile validation.
- **Risk:** Partial updates can make settings writes, OTA slots and release
  compatibility checks disagree.
- **Resolution:** Generate derived values from one canonical board schema;
  CI validates partition boundaries, offsets, sizes, linker/flash assumptions
  and generated release metadata against that schema.

### TD-009 — Settings lack a customer reset and migration lifecycle
- **Severity:** P2 · **Status:** Partially resolved
- **Evidence:** The record has a format version, but migration is a hardcoded
  legacy address. `encode_config` rejects empty Wi-Fi credentials and there
  is no customer credential-clear/factory-reset operation.
- **Risk:** Schema evolution becomes ad hoc and customers can be trapped with
  stale credentials or require serial access.
- **Resolution:** Added an MLR2 settings record that can persist an empty
  credential state, a RAM credential-clear operation and backward decoding of
  MLR1 records. New writes migrate to MLR2. A customer-facing authenticated
  reset/reprovisioning flow and power-loss qualification are still required.

### TD-010 — CI grants write permission to build and test steps
- **Severity:** P2 · **Status:** Open
- **Evidence:** `.github/workflows/rust-firmware.yml` grants
  `contents: write` to the job that checks out and executes toolchains,
  dependencies, tests and firmware builds.
- **Risk:** A compromised dependency or test step can use the token to modify
  repository contents.
- **Resolution:** Split read-only validation from publication; give write
  permission only to a minimal publishing job. Remove repository mutation
  from build/test steps.

### TD-011 — One-command flasher queries the wrong workflow filename
- **Severity:** P2 · **Status:** Open
- **Evidence:** `flash-latest-linux.sh` requests `rust-experiment.yml`,
  while the checked-in workflow is `rust-firmware.yml`.
- **Risk:** Latest-build discovery fails despite successful CI runs.
- **Resolution:** Correct the workflow identifier and smoke-test the lookup,
  artifact selection and checksum verification.

### TD-012 — Documentation and policy changes bypass CI path filters
- **Severity:** P2 · **Status:** Open
- **Evidence:** Workflow path filters omit `docs/**`; pull-request filters
  also omit `POLICIES.md`.
- **Risk:** Changes to architecture, security policy and this debt register can
  bypass expected automated review.
- **Resolution:** Include docs and policy files in push and pull-request
  filters, or remove path filters if the runtime cost is acceptable.

### TD-013 — No typed health model exists for startup/recovery decisions
- **Severity:** P2 · **Status:** Resolved in the startup-health change
- **Evidence:** Network/control status is represented by task-start atomics
  and serial log messages rather than a shared typed state model.
- **Risk:** OTA confirmation and future recovery logic infer health from
  implementation details and can report false readiness.
- **Resolution:** Added a no-allocation milestone model in
  `lunar-core::health` and an atomic platform adapter. Serial logs are emitted
  from the state transition that performs confirmation.

### TD-014 — Chip-family compile support is conflated with board support
- **Severity:** P2 · **Status:** Open
- **Evidence:** ESP32-S3 is described as emulator-only, while common firmware
  still compiles shared main/control/storage paths. Profiles are not the
  authoritative initializer and the physical LED driver is absent.
- **Risk:** A successful cross-compile/emulator boot can be mistaken for a
  supported physical board.
- **Resolution:** Separate chip HAL capability from concrete board support;
  require explicit board implementation and qualification state before
  enabling customer/production packaging.

### TD-015 — CI action/toolchain provenance is not uniformly pinned
- **Severity:** P2 · **Status:** Open
- **Evidence:** Actions use mutable major tags (checkout/cache/setup-go);
  Xtensa setup uses a version tag. Some binary downloads are checksum-pinned,
  but the approach is not uniform.
- **Risk:** Upstream tag movement or compromise can change build inputs without
  a repository change.
- **Resolution:** Pin actions to reviewed commit SHAs, document update cadence,
  verify toolchain downloads and tie caches to exact toolchain identities.

### TD-016 — OTA descriptor encodes two identical slot images
- **Severity:** P2 · **Status:** Open
- **Evidence:** The descriptor stores two image sizes/digests and the Go
  release tool writes the same position-independent image as both
  `app-a.bin` and `app-b.bin`; platform code selects the index by slot.
- **Risk:** Release protocol is coupled to storage topology for no useful
  product-level distinction.
- **Resolution:** Replacement design authenticates one image artifact and
  target compatibility; the device chooses the inactive slot from its own
  validated partition table.

### TD-017 — OTA version check has no persistent anti-rollback authority
- **Severity:** P1 · **Status:** Open
- **Evidence:** Preflight compares the signed version to
  `DeviceIdentity.current_version`, supplied by the caller. No persistent
  trusted monotonic version is loaded/enforced before erase.
- **Risk:** A valid old signed image can be accepted if the caller supplies
  stale or resettable version state.
- **Resolution:** Model anti-rollback and reset/power-loss semantics in
  emulator/fault tests, then select hardware-backed production enforcement.
  Physical eFuse programming remains disabled until explicitly approved.

### TD-018 — Platform/storage adapters erase error context
- **Severity:** P2 · **Status:** Open
- **Evidence:** Flash, partition and OTA failures are commonly mapped to
  `()`; callers emit generic messages.
- **Risk:** Permanent layout errors, transient I/O faults and integrity
  failures cannot be handled or diagnosed differently.
- **Resolution:** Introduce typed error categories, bounded diagnostic codes
  and retryability semantics without logging secrets.

### TD-019 — OTA fault tests do not model the full device transaction
- **Severity:** P1 · **Status:** Open
- **Evidence:** Portable tests cover short reads, digests and readback, while
  emulator rollback tests are separate from a real network-to-flash-to-boot
  transaction. The fake flash does not model every power-loss/erase/write/
  activate boundary or encrypted-flash behavior.
- **Risk:** Unit tests can pass while real interruption/reboot behavior fails.
- **Resolution:** Add a fault-injecting flash/boot-state model for every
  erase/write/read/activate boundary, stream truncation/trailing data,
  alignment, slot bounds and restart; then perform approved hardware tests.

The replacement OTA design is specified in [OTA_ARCHITECTURE.md](OTA_ARCHITECTURE.md). It is a deliberate redesign, not an incremental extension of v2.

## Resolution order

1. Contain P1 risks: OTA confirmation, unauthenticated control, storage/NVS
   overlap, hardcoded hardware identity and credential exposure design.
2. Establish one source of truth for board profile, partition geometry,
   settings schema and device health.
3. Replace OTA coherently in Rust: release format/tool, signed metadata,
   simple HTTP delivery, streaming installation, anti-rollback, activation,
   rollback and fault injection. Retire Go/Worker only after replacement
   coverage is complete.
4. Harden CI permissions, provenance, action pinning and operator tooling.
5. Complete onboarding, credential protection, physical LED integration and
   long-duration hardware qualification.

## Audit boundary

This source audit cannot establish silicon eFuse behavior, physical flash
semantics, RF/electrical/thermal performance or manufacturing recovery. These
remain hardware qualification tasks under `POLICIES.md`. No hardware was
flashed or provisioned during this audit.
