# Technical debt and architecture risk register

**Audit baseline:** `d09f7e4302d54740b17ba94799f29003194e0ee0`  
**Scope:** active Rust firmware, board profiles, flash/storage, network/control,
OTA, release tooling and CI. This is a source audit, not hardware qualification.

Severity: **P0** critical irreversible/security hazard; **P1** production
blocker or likely field/security failure; **P2** substantial reliability or
maintenance risk; **P3** cleanup. Emulator success is not physical
qualification. Resolved findings describe code changes, not proof of hardware
behavior.

## Findings

### TD-001 — OTA is not integrated into the running firmware
- **Severity:** P1 · **Status:** Open
- **Evidence:** The Rust manifest parser and host release tool exist, and
  `src/platform/ota.rs` has a flash adapter. There is still no device-side
  manifest fetch, image source, streaming network downloader or update
  scheduler. The new release package is not consumed by the running device.
- **Risk:** OTA-looking components can be mistaken for a working end-to-end
  update path.
- **Resolution:** Implement the new Rust-only HTTP transport, signed manifest
  preflight, streaming flash transaction, inactive-slot activation, first-boot
  health confirmation and fault-injected recovery tests.

### TD-002 — Provisional OTA v2 still has duplicate protocol/tooling sources
- **Severity:** P1 · **Status:** Partially resolved
- **Evidence:** The new canonical manifest and host tool are Rust
  (`crates/lunar-core/src/update.rs`, `tools/release`), and the trust anchor
  is centralized in `crates/lunar-core/src/crypto.rs`. The old Go v2
  implementation, duplicate Go key and Cloudflare Worker still exist.
- **Risk:** Two release paths can drift or be used accidentally; the old path
  retains unnecessary operational complexity.
- **Resolution:** Finish and qualify the Rust HTTP-to-flash path, migrate
  release publication, then remove `ota/v2`, `tools/ota`, `ota/pubkey.go`
  and `relay/` in one deliberate retirement change. CI currently checks the
  Go/Rust public keys match during the transition.

### TD-003 — Runtime hardware identity is not detected
- **Severity:** P1 · **Status:** Partially resolved
- **Evidence:** The canonical TOML profile now generates firmware identity and
  configuration offsets. The build validates partition geometry and checks
  the legacy JSON mirror. However, MCU revision and flash capacity are still
  reported from compile-time profile expectations rather than independently
  read from the actual chip.
- **Risk:** A mismatched or changed board can report the expected identity and
  accept an image intended for different hardware.
- **Resolution:** Add supported ESP32 runtime chip/revision and flash-capacity
  detection, compare every detected fact with the selected profile, and fail
  closed before any erase/write. Unknown identities must not be guessed.

### TD-004 — OTA first-boot health confirmation needed a real readiness contract
- **Severity:** P1 · **Status:** Partially resolved
- **Evidence:** A typed, allocation-free startup health model now requires
  configuration load, radio initialization, network runner, reconnect
  supervisor, network monitor, a polled/listening HTTP socket and a lamp
  output tick. Confirmation is attempted only after those milestones.
- **Risk:** This improves the previous task-entry flags, but host tests do not
  prove every runtime task-failure, watchdog, timeout or power-loss path.
- **Resolution:** Add bounded health deadlines and fault-injected reboot tests.
  Keep external router association/DHCP out of the required health contract:
  customer router availability is not proof of firmware integrity.

### TD-005 — Local control is unauthenticated and state-changing GET
- **Severity:** P1 · **Status:** Open
- **Evidence:** `src/control.rs` exposes power/brightness/scene mutations on
  unauthenticated TCP port 80 using GET routes. The request parser only needs
  the request line and does not authenticate a paired client.
- **Risk:** Any LAN peer can control the lamp; browser-originated cross-site
  requests can trigger mutations.
- **Resolution:** Define a headless-device pairing model, require authorization
  for mutations, use non-GET methods, validate origin/host and add request
  boundary, replay and unauthorized-access tests.

### TD-006 — Customer Wi-Fi credentials are stored in ordinary flash
- **Severity:** P1 · **Status:** Open
- **Evidence:** Settings records serialize SSID/password into the flash
  journal. The current profile does not enable or qualify flash encryption.
- **Risk:** Physical flash extraction/dumps can expose customer credentials.
- **Resolution:** Design and qualify Secure Boot/flash encryption and verify
  the encrypted write path. Define reset/reprovisioning and recovery. Physical
  eFuse programming remains prohibited unless separately approved.

### TD-007 — Legacy configuration occupied a region labelled NVS
- **Severity:** P1 · **Status:** Resolved at the partition-layout level
- **Evidence:** The historical record at `0xA000` was inside the old
  `0x9000..0xF000` partition labelled NVS.
- **Resolution:** The region is now explicitly named `legacy_cfg`; the
  historical address is preserved and generated from the canonical profile.
  A separate NVS partition is reserved at `0x390000`. Build-time validation
  proves both regions match the partition CSV and the legacy record fits
  inside its dedicated region. Erasing the old record after successful
  migration remains tracked under TD-009.

### TD-008 — Board, partition and release geometry was duplicated
- **Severity:** P1 · **Status:** Partially resolved
- **Evidence:** The classic ESP32 TOML profile now generates firmware identity
  and config offsets; build.rs checks flash bounds, alignment, overlaps,
  config/legacy/NVS geometry and OTA slot count/size. CI compares the old JSON
  release-tool profile with the TOML source.
- **Risk:** The old JSON mirror and hardcoded config-size constant remain
  transition-era duplication; runtime facts are not yet detected (TD-003).
- **Resolution:** Remove the JSON mirror when Go v2 is retired and generate
  all remaining storage constants, including config size, from the canonical
  profile.

### TD-009 — Settings migration/reset lifecycle is incomplete
- **Severity:** P2 · **Status:** Partially resolved
- **Evidence:** MLR2 records support an empty Wi-Fi credential state, RAM
  credential clearing and backward decoding of MLR1. New writes use MLR2.
  There is no customer-facing authenticated reset/reprovisioning flow, and
  the legacy record is not yet erased after migration.
- **Risk:** Customers can remain trapped with stale credentials; old plaintext
  credential bytes may remain in the legacy partition after migration.
- **Resolution:** Add a safe reset/pairing flow, power-loss-safe migration
  completion marker and best-effort verified erasure of the legacy region
  after the new journal record is committed.

### TD-010 — CI write permission was granted to build/test execution
- **Severity:** P2 · **Status:** Resolved
- **Evidence:** Previously the firmware build job held repository write access.
- **Resolution:** Validation now has read-only contents permission. A separate
  dependent publishing job receives write permission only after validation
  succeeds.

### TD-011 — One-command flasher queried the wrong workflow filename
- **Severity:** P2 · **Status:** Resolved
- **Evidence:** The flasher previously requested `rust-experiment.yml`.
- **Resolution:** It now requests `rust-firmware.yml`; CI checks the reference.
  The package flasher also verifies `SHA256SUMS` before flashing.

### TD-012 — Documentation and policy changes could bypass CI filters
- **Severity:** P2 · **Status:** Resolved
- **Resolution:** Push and pull-request path filters include `docs/**` and
  `POLICIES.md`.

### TD-013 — Startup/recovery decisions lacked a typed health model
- **Severity:** P2 · **Status:** Resolved in code; runtime qualification open
- **Resolution:** Added `lunar-core::health::StartupHealth` and an atomic
  platform adapter. Required startup milestones are explicit and unit-tested.

### TD-014 — Chip-family compile support is conflated with board support
- **Severity:** P2 · **Status:** Open
- **Evidence:** ESP32-S3 remains an emulator/portability target, not an approved
  physical board. The actual LED driver is also not implemented.
- **Risk:** A successful cross-compile/emulator boot can be mistaken for
  manufacturing support.
- **Resolution:** Require a concrete board profile, pin/clock/flash facts,
  physical qualification and LED electrical interface before enabling a
  production package for a new board.

### TD-015 — CI action/toolchain provenance is not uniformly pinned
- **Severity:** P2 · **Status:** Open
- **Evidence:** Actions use mutable major tags (checkout/cache/setup-go), and
  some toolchain setup relies on version tags rather than immutable digests.
- **Risk:** Upstream tag movement or compromise can change build inputs without
  a repository change.
- **Resolution:** Pin actions to reviewed commit SHAs, verify toolchain
  downloads, document update cadence and tie caches to exact toolchain
  identities.

### TD-016 — Provisional OTA v2 encodes two copies of one image
- **Severity:** P2 · **Status:** Partially resolved
- **Evidence:** The new Rust manifest authenticates one application image; the
  old v2 descriptor still carries two slot hashes and the Go tool emits
  `app-a.bin` and `app-b.bin`.
- **Resolution:** Use the new single-image manifest and have the device select
  its inactive partition from the validated partition table. Remove v2 only
  after end-to-end replacement validation.

### TD-017 — OTA has no persistent anti-rollback authority
- **Severity:** P1 · **Status:** Open
- **Evidence:** The provisional installer compares against a caller-supplied
  `current_version`; no trusted monotonic floor is loaded and enforced
  before erase. The new manifest includes a security version but no persistent
  enforcement path yet.
- **Risk:** An older, correctly signed release can be replayed if version state
  is stale or resettable.
- **Resolution:** Implement and fault-test a persistent development floor,
  document its physical-attacker limitation, and design hardware-backed
  production enforcement separately. Do not burn eFuses without explicit
  approval.

### TD-018 — Platform/storage adapters erase useful error context
- **Severity:** P2 · **Status:** Open
- **Evidence:** Flash, partition and OTA failures are commonly mapped to
  `()`; callers emit generic messages.
- **Risk:** Permanent layout errors, transient I/O faults and integrity failures
  cannot be handled or diagnosed differently.
- **Resolution:** Introduce typed error categories, bounded diagnostic codes
  and retryability semantics without logging secrets.

### TD-019 — OTA fault tests do not model the full device transaction
- **Severity:** P1 · **Status:** Open
- **Evidence:** Portable tests cover parts of parsing, digest and readback.
  Emulator rollback tests are separate from a real network-to-flash-to-boot
  transaction. There is no injected power loss at every erase/write/readback/
  activate boundary.
- **Risk:** Unit tests can pass while real interruption/reboot behavior fails.
- **Resolution:** Add a fault-injecting flash/boot model for every transaction
  boundary, malformed/truncated HTTP response, digest mismatch, slot bounds,
  restart and rollback. Then perform approved hardware qualification.

### TD-020 — Plain-HTTP update origin has not been selected
- **Severity:** P1 · **Status:** Open
- **Evidence:** The new architecture intentionally removes TLS and requires a
  static HTTP origin that does not redirect to HTTPS. No production host,
  domain, availability plan or artifact-retention policy is selected.
- **Risk:** Firmware can be correct but devices cannot reach a reliable update
  source. A provider that silently redirects to HTTPS breaks the protocol.
- **Resolution:** Select a stable static HTTP origin, test it from the actual
  ESP32 HTTP client, define immutable versioned paths and retention/rollback
  policy. The origin is untrusted for authenticity; signatures remain the
  authority.

### TD-021 — Local control can cause excessive flash writes
- **Severity:** P1 · **Status:** Open
- **Evidence:** A successful state-changing GET currently calls
  `FlashConfigStore::save`, which erases/writes a journal slot. There is no
  authorization, rate limit or persistence debounce.
- **Risk:** A LAN peer or rapidly moving brightness slider can cause avoidable
  flash wear and degrade device lifetime.
- **Resolution:** Separate volatile live lamp state from persisted preferences;
  persist only deliberate changes after a debounce window, enforce request
  rate limits and authorize writes. Test endurance/write counts.

### TD-022 — 24/7 Wi-Fi, thermal and reconnect behavior is not qualified
- **Severity:** P2 · **Status:** Open
- **Evidence:** Station networking is started for normal operation. There is
  no long-duration power/thermal evidence for the final enclosure, radio
  duty-cycle policy or brownout/reconnect qualification.
- **Risk:** Prototype behavior may not be safe or stable in a continuously
  powered customer lamp.
- **Resolution:** Measure the final board/enclosure under normal and poor
  signal conditions; define reconnect/backoff and update-check scheduling;
  test continuous operation and power interruption.

### TD-023 — Physical LED output is not implemented
- **Severity:** P1 · **Status:** Open
- **Evidence:** The firmware currently has a software output/state loop, not a
  qualified driver for the final warm-white LED strip and electrical
  interface.
- **Risk:** UI and state logic can pass tests while the actual lamp has
  electrical, thermal, flicker or brightness-control defects.
- **Resolution:** Select the LED strip/driver/interface, implement a
  board-specific output driver and qualify current limits, thermal behavior,
  startup/shutdown and fault handling.

## Resolution order

1. Finish the Rust OTA path: strict HTTP parser/client, static HTTP origin,
   signed manifest preflight, bounded streaming, flash activation and
   fault-injected recovery.
2. Add persistent anti-rollback semantics and complete first-boot health
   qualification while keeping physical eFuse programming disabled.
3. Secure local control and stop state changes from causing flash writes on
   every request.
4. Complete runtime hardware detection and settings migration/reset.
5. Define Secure Boot/flash encryption manufacturing and recovery without
   performing irreversible operations.
6. Complete captive-portal onboarding, physical LED driver, 24/7 thermal and
   power qualification.
7. Pin CI actions/toolchains and retire Go v2/Worker after replacement proof.

## Audit boundary

This source audit cannot establish silicon eFuse behavior, physical flash
semantics, RF/electrical/thermal performance or manufacturing recovery. These
remain qualification tasks under `POLICIES.md`. No hardware was flashed or
provisioned during this audit.
