# Moon Lamp Firmware Platform Plan

**Status:** Proposed architecture and implementation roadmap  
**Working branch:** `dev`  
**Production branch:** `main`  
**Current hardware:** Classic ESP32, ESP32-D0WD-V3, 4 MB flash  
**Product direction:** Single-colour warm-white LED lighting, controlled over the customer's local Wi-Fi

This document is the engineering plan for evolving `esp32-lunar` from a working classic-ESP32 prototype into maintainable, multi-hardware Moon Lamp firmware suitable for customer devices.

The plan deliberately separates decisions we can make now from details that must wait for the production PCB, LED strip, power supply, and final MCU selection.

---

## 1. Product goals and non-negotiable requirements

1. A lamp must continue providing light when Wi-Fi, the router, the internet, or the OTA service is unavailable.
2. A customer must not be able to install firmware built for a different MCU, board, flash layout, or incompatible hardware revision.
3. An update must never erase the currently bootable application before the replacement image has been downloaded and validated.
4. A failed update must recover automatically to the last confirmed image.
5. Customer setup must be simple: Wi-Fi credentials only. Engineering and OTA configuration are not customer-facing settings.
6. Basic control must work locally without a cloud account or internet connection.
7. Device credentials and identity must be unique per manufactured unit; no shared production setup password.
8. Production firmware must be tested on the actual target hardware and inside the assembled lamp, including long-duration thermal and power testing.
9. No irreversible security fuses or anti-rollback settings are enabled on development units. Those are manufacturing decisions after recovery and provisioning are proven.
10. The existing classic ESP32 product line must remain supportable if a later manufacturing revision adopts another MCU.

## 2. Repository and multi-MCU strategy

### 2.1 Use one repository, not one branch per MCU

Keep one Git repository for the Moon Lamp product family. MCU variants are **platforms/build targets**, not long-lived Git branches.

Branches represent the software lifecycle:

- `main`: production/stable firmware. Only validated, release-ready changes are merged here. The production OTA channel reads releases created from this branch.
- `dev`: integration and development firmware. CI may compile and test it, but it must not publish to the production release feed or be advertised to customer devices.
- Short-lived feature branches may be used when useful, then merged into `dev`. Do not create permanent branches for ESP32, ESP32-S3, ESP32-C3, etc.

A hardware-specific release is selected by the release pipeline and signed metadata, not by checking out a different permanent branch.

### 2.2 Proposed repository layout

Introduce this structure incrementally; do not move working code simply for cosmetic consistency.

```text
/
├── app/                    # Product behaviour and application lifecycle
├── core/                   # Portable lighting, settings, state machines
├── control/                # Local HTTP API, UI, discovery
├── provisioning/           # Customer Wi-Fi onboarding
├── ota/                    # Portable OTA protocol, manifest and validation
├── platforms/
│   ├── esp32/              # ESP32-family hardware adapters
│   └── ...                 # Add another MCU family only when selected
├── boards/
│   ├── moonlamp-esp32-rev-a/
│   │   ├── board.yaml      # Board identity, pins, flash/layout constraints
│   │   └── ...             # Board-specific configuration
│   └── ...                 # Future production board revisions
├── bootloader/
│   ├── esp32/              # ESP32-specific bootloader and flash layout
│   └── ...                 # Separate bootloader per architecture/family
├── tools/
│   ├── ota/                # Signing, manifest and release tooling
│   └── manufacturing/      # Provisioning and factory test tooling
├── relay/                  # OTA metadata and artifact relay
├── docs/
│   ├── PRODUCT_FIRMWARE_PLAN.md
│   ├── HARDWARE_COMPATIBILITY.md
│   └── MANUFACTURING.md
└── .github/workflows/      # Build/test/release matrix
```

This is a target structure, not a one-shot cosmetic refactor. Keep the project compiling while extracting responsibilities in small, testable steps. The prototype OTA/bootloader contract is explicitly being replaced by OTA v2 because no production devices exist.

### 2.3 Keep shared code genuinely portable

- Portable packages must not import TinyGo `machine`, ESP registers, ESP flash routines, or family-specific drivers.
- Put hardware operations behind narrow interfaces (for example, light output, persistent storage, network control, device identity, and reboot).
- Implement those interfaces in platform/board adapters.
- Keep MCU-specific bootloader code, linker/build settings, flash maps, and chip registers inside their platform directories.
- Avoid a generic abstraction for every peripheral before a second implementation exists. Extract an interface when there is a real second target or a clear testability benefit.
- Prefer explicit build targets and configuration over a forest of conditional compilation and runtime guesses.
- Keep independent build/test jobs per supported target. A failed target must not be hidden by a successful build of another target.

A single repo lets us share product logic, OTA protocol, UI, tests, release tooling and documentation. It does **not** mean one binary or one bootloader should be expected to run on every MCU.

### 2.4 TinyGo and Go module boundaries

The current firmware uses TinyGo and hardware-specific imports. Before extracting packages, confirm which dependencies compile under normal Go and which require TinyGo. Keep host-testable protocol, manifest, cryptography and state-machine packages testable with normal Go. Keep platform entry points and hardware drivers in target-specific packages. Do not split into multiple Go modules until dependency/build constraints demonstrate that it is necessary; a premature module split would add versioning and CI complexity without improving device safety.

## 3. Hardware identity and compatibility model

Each firmware build has a declared target identity. Each device reports or locally determines its own identity. Compatibility is checked on-device even if the server already filters releases.

### 3.1 Identity fields

The versioned device/build identity should cover at least:

| Field | Purpose |
|---|---|
| `schema_version` | Version of the identity/manifest contract |
| `product_id` | Product family, e.g. `moonlamp` |
| `board_id` | Exact PCB/board definition, e.g. `moonlamp-esp32-rev-a` |
| `hardware_revision` | PCB revision and supported revision range |
| `mcu_family` | Architecture/family, e.g. `esp32` |
| `mcu_variant` | Exact supported silicon target where reliably detectable |
| `flash_min_bytes` | Minimum required flash capacity |
| `flash_layout_id` | Exact partition/slot layout expected by this image |
| `bootloader_abi` | Bootloader/application compatibility contract |
| `security_version` | Security downgrade policy, introduced only when ready |

The device identifier is separate from compatibility identity. Use the factory-programmed chip identifier/MAC as an input to a unique device ID where appropriate, but do not treat a MAC address as proof of board revision or flash layout.

### 3.2 Trustworthiness of identity

Do not trust a board ID supplied by an unauthenticated customer portal or ordinary mutable configuration file.

- Detect MCU family/variant using silicon identification APIs/registers where supported.
- Compare the verified board-profile flash capacity with the image requirement. The current prototype uses a 4 MiB profile value; live JEDEC flash-capacity detection remains open.
- Compile the board identity and flash-layout ID into the board-specific firmware and bootloader.
- Where the PCB revision cannot be electronically detected, provision it at manufacturing and protect it from normal customer modification. Treat this as a declared manufacturing identity, not a silicon fact.
- Validate that the compiled target agrees with detected silicon before enabling OTA.
- Unknown or contradictory identity means **no OTA**, not best-effort installation.

## 4. Signed OTA compatibility and release routing

### 4.1 Replace the prototype manifest with OTA v2

The current five-field text manifest is prototype-only and will be removed. OTA v2 uses the fixed-layout binary descriptor and single-object metadata envelope defined in [HARDWARE_COMPATIBILITY.md](HARDWARE_COMPATIBILITY.md). The signature covers every compatibility field, release channel, version, artifact size, and artifact hash.

The OTA v2 descriptor includes:

- Product ID.
- Board ID or explicit compatible board IDs/ranges.
- MCU family and exact target variant.
- Minimum flash size and flash-layout ID.
- Required bootloader ABI/version.
- Firmware version and security version.
- Artifact size and SHA-256 for each image/slot as applicable.
- Manifest schema version and release channel.

Do not implement a legacy parser, dual-format mode, or prototype-state migration. The current development unit will be reinstalled over USB after the complete OTA v2 stack is tested. Unknown schema versions, malformed values, unsupported identifiers, and invalid lengths fail closed.

### 4.2 Server-side routing and device-side enforcement

A device update check should identify its product, board, MCU target, hardware revision, bootloader ABI, flash layout, installed version and channel. The update service returns only a signed compatible release.

The device must independently verify:

1. The metadata signature against the trusted public key.
2. Manifest schema and all required fields.
3. Product, board, MCU family and MCU variant compatibility.
4. Hardware revision compatibility.
5. Verified board-profile flash capacity and exact flash-layout compatibility.
6. Required bootloader ABI.
7. Image size bounds and target slot capacity.
8. Version/security downgrade policy.

Reject an incompatible update before erasing any flash sector. Server filtering is an efficiency and release-management feature, never the security boundary.

### 4.3 Artifact separation

Build and publish distinct artifacts for each board target. Do not publish one generic `firmware.bin` if it could be mistaken for a universal image. Artifact names should make the target explicit, for example:

```text
moonlamp-esp32-classic-rev-a-vNN/
moonlamp-esp32-s3-rev-b-vNN/
```

Each artifact is built with its own target compiler settings, linker layout, bootloader assumptions, and tests. A target must pass its own build and validation gates before it can be included in a release.

### 4.4 Channels

- `stable`: customer devices by default; points only to signed production releases made from `main`.
- `development`: engineering/test devices only; uses the separate `/dev/latest` metadata feed and versioned `dev-vN` assets.
- A device must not silently switch channels because of a firmware update or customer-facing setting.
- Production manufacturing provisions the stable channel. Development channel selection requires an engineering process and must not be exposed in the ordinary customer portal.
- The relay keeps `/latest` pointed at the latest stable release and `/dev/latest` pointed at a mutable development metadata release. Development releases are GitHub prereleases and never become the stable latest release.

## 5. Bootloader and rollback safety

The bootloader is platform-specific and is part of the trusted computing base.

- Replace the prototype bootloader contract with the OTA v2 bootloader and explicitly version its ABI and boot-state format.
- Define a bootloader ABI so an application can declare which bootloader contract it needs.
- Bootloader verifies image structure, target identity, slot bounds, and integrity before jumping to an image.
- Application OTA validation and bootloader validation are independent layers. The bootloader must not assume the application already checked compatibility.
- Preserve the currently confirmed slot until the candidate image is completely downloaded, written, read back, and hash-verified.
- Keep the current first-boot confirmation timeout and rollback model, with tests for reset/power loss at each transition.
- Never attempt to OTA-update a bootloader with an application image. Bootloader upgrades, if ever needed, require a separate signed, power-fail-safe design and explicit recovery plan.
- Add hardware-in-the-loop tests for wrong-target images, corrupted images, interrupted writes, failed confirmation, and recovery.
- Do not enable irreversible eFuse anti-rollback or secure-boot production settings until key custody, recovery, factory programming, and RMA procedures are documented and tested.

## 6. Branch, CI, and release policy

### 6.1 Branch meanings

| Branch | Purpose | May publish customer release? |
|---|---|---|
| `main` | Production/stable | Yes, after all required gates pass |
| `dev` | Integration/development | No |
| Short-lived feature branch | Isolated change | No |

Do not merge unvalidated work directly into `main`. Merge `dev` to `main` only after target builds, automated tests, hardware tests, release review, and rollback checks pass.

### 6.2 CI stages

1. Formatting, static checks and host unit tests.
2. Manifest parser, signature, compatibility and downgrade-policy tests.
3. Portable core tests, including fake hardware adapters.
4. Build each supported board/MCU target in a matrix.
5. Audit memory use and allocations for constrained TinyGo targets.
6. Inspect image sizes against the target flash layout.
7. Validate generated metadata and signatures with independent host tooling.
8. Run hardware-in-the-loop tests on representative hardware.
9. Publish signed stable artifacts only from `main`.
10. Keep development artifacts separate from the production release feed.

A documentation-only change need not trigger an expensive firmware build, but CI configuration changes must be tested deliberately.

## 7. Lighting and hardware direction

The current product direction is a single-colour warm-white LED strip controlled over local Wi-Fi. Exact LED voltage, current, colour temperature, density, PWM frequency and driver topology remain open until hardware selection.

- Use a suitable external MOSFET/current driver; never drive the strip directly from an MCU GPIO.
- Keep the lighting behaviour portable and the PWM/driver implementation board-specific.
- Use hardware PWM where supported, with tested frequency/resolution and perceptually appropriate dimming.
- Lighting must continue when networking is down or OTA is unavailable.
- Persist user settings safely, with defaults and corruption recovery.
- Measure low-brightness flicker, audible noise, LED temperature, regulator temperature and total power in the assembled enclosure.
- Avoid deep sleep during normal operation if immediate Wi-Fi control is a product requirement. Evaluate Wi-Fi modem sleep and event-driven network activity using measured current and temperature.
- Do not claim a thermal fix from firmware settings alone; validate the power supply, regulator, enclosure, airflow and LED heat as a complete system.

## 8. Networking and customer experience

### Provisioning

- Temporary setup AP only when first provisioning, explicitly requested, or after a defined recovery policy.
- Customer portal exposes only Wi-Fi SSID and password.
- No OTA URL, MCU target, debug controls, channel selector, or engineering options.
- Unique per-device setup credentials in production; never ship a shared default password.
- Validate credentials, save safely, attempt connection, and provide clear recovery behaviour.
- Do not leave the setup AP permanently enabled during normal use.

### Normal local control

- Lamp joins the customer's 2.4 GHz Wi-Fi network.
- Provide a local web interface and authenticated local control API.
- Advertise a friendly mDNS hostname such as `moonlamp-<short-id>.local`.
- Provide discovery fallback because mDNS is not reliable on every router/network.
- DHCP address changes must not require customer configuration.
- Basic control must not depend on cloud services.
- Local API authentication and CSRF/origin protections must be designed before exposing state-changing endpoints.
- Remote/out-of-home control is a later optional product decision, not a dependency for the first customer release.

## 9. Configuration, identity, and manufacturing

Define a factory provisioning process before customer production. Each unit should receive:

- Unique device ID.
- Board/product identity and hardware revision.
- Unique setup credential or secure onboarding secret.
- Stable OTA channel.
- Approved bootloader and firmware baseline.
- Manufacturing test result and firmware compatibility profile.

Store credentials using the strongest supported protection for the selected MCU and production security configuration. The current classic ESP32 prototype does not yet provide secure boot or flash encryption; document this limitation and do not claim production-grade credential confidentiality until the manufacturing security design is implemented.

Manufacturing tools should validate the exact board/MCU/flash target before writing any image. A wrong-target factory image must fail before erase/write. Record device identity, board revision, firmware version, bootloader version, and test outcome for traceability.

## 10. Implementation roadmap

Work in small, independently tested increments on `dev`. The current prototype OTA path is not a compatibility constraint; the new OTA v2 stack must be complete and tested before the development ESP32 is reinstalled over USB.

### Phase 0 — Establish branch/release discipline

- [x] Create `dev` from the stable `main` baseline.
- [x] Ensure dev pushes run CI and publish only prerelease artifacts to the development feed; they cannot publish to the stable endpoint.
- [x] Define main-only stable release behaviour: stable publication is gated to `main`, an explicitly enabled release, a verified non-generic board profile, and the stable channel.
- [ ] Protect `main` with required CI/review rules where repository settings permit.

### Phase 1 — Inventory and compatibility specification

- [x] Record the current ESP32 chip, generic 30-pin development-board class, TinyGo target, 4 MiB flash, partition map, bootloader ABI, and image layout as candidate MCU/board profiles. Exact vendor/model, PCB revision, GPIO map, and crystal marking remain unverified.
- [x] Document the prototype manifest, metadata bundle, relay contract, signing-key responsibilities, and boot-state format as part of the replacement design.
- [x] Define the OTA v2 hardware identity, binary descriptor, metadata envelope, and bootloader image descriptor in `HARDWARE_COMPATIBILITY.md`.
- [x] Freeze exact binary field offsets/widths for the OTA v2 and image descriptors.
- [x] Implement fail-closed compatibility rules and host compatibility tests.
- [x] Decide on a clean USB reinstallation; no legacy OTA or boot-state migration will be supported.

### Phase 2 — Host-testable compatibility layer

- [x] Add OTA v2 descriptor types, encoder/decoder, and strict validation.
- [x] Add host tests for matching and mismatching product, board, MCU, PCB revision, MCU silicon revision, flash size/layout, and bootloader ABI.
- [x] Add malformed magic/length/schema/enum/padding/reserved-byte and overflow tests.
- [x] Add metadata envelope and Ed25519 tests proving compatibility fields are authenticated.
- [x] Add release tooling that validates descriptor fields and refuses invalid or unsigned stable releases.
- [ ] Add independent published golden byte/signature vectors and cross-check them with a second implementation.

### Phase 3 — Classic ESP32 enforcement

- [x] Read ESP32 package identity and silicon revision from eFuses and cross-check against the compiled target. Runtime flash-capacity detection remains open; the prototype uses its verified 4 MiB board-profile value.
- [x] Generate the classic board identity, hardware/MCU revision bounds, flash layout, bootloader ABI, OTA image-format constants, and TinyGo target from one canonical profile for firmware, bootloader, release tooling, and USB flashing.
- [x] Check signed release identity, compatibility, signed image size, and the image compatibility prefix before erasing the inactive slot; verify the complete image and readback digest before committing pending state.
- [x] Add bootloader-side image-descriptor, board identity, layout, ABI, MCU revision, flash requirement, and segment-bound checks before copying any segment.
- [x] Add host tests for wrong-target descriptor/image rejection.
- [x] Add a shared board-profile generator and CI checks proving firmware, bootloader, release tooling, and profile data use the same canonical identity.
- [ ] Add hardware tests proving a rejected update leaves the active slot unchanged.
- [ ] Verify OTA v2 A/B install, confirmation, rollback and USB recovery on the development ESP32 after the new stack passes automated checks.

### Phase 4 — Build and release matrix

- [x] Define an explicit canonical build configuration per supported board target (currently the classic ESP32 development board only).
- [x] Make CI build and test the currently supported target independently; add another matrix entry only when a second hardware target is implemented.
- [ ] Produce target-named artifacts and signed target-specific manifests.
- [x] Route stable devices only to stable compatible releases.
- [x] Keep dev builds out of the stable release endpoint.
- [x] Add a separate development feed for engineering devices.

### Phase 5 — Platform/core separation

- [ ] Extract portable product state machines and logic from hardware-specific entry points.
- [ ] Define narrow interfaces for LED output, settings storage, network operations, device identity and reboot.
- [ ] Implement classic ESP32 adapters first.
- [ ] Keep the current TinyGo target compiling and allocation/heap audits passing throughout.
- [ ] Add a second MCU platform only after the manufacturing hardware decision is made.

### Phase 6 — Product features and manufacturing readiness

- [ ] Implement warm-white PWM lighting engine and hardware driver.
- [ ] Implement local web control, mDNS and discovery fallback.
- [ ] Complete Wi-Fi power/thermal measurements.
- [ ] Implement unique identity and credentials provisioning.
- [ ] Define secure boot, flash encryption, key custody, anti-rollback and RMA strategy for the selected production MCU.
- [ ] Complete 24/7 soak, power-interruption, Wi-Fi-loss, OTA rollback and environmental tests.

## 11. Definition of done for hardware compatibility

Hardware compatibility is not complete until all of the following are true:

- A valid image for the exact board is accepted.
- An image for a different MCU is rejected.
- An image for a different board or unsupported hardware revision is rejected.
- An image requiring more flash than installed is rejected.
- An image with a different flash layout is rejected.
- An image requiring an unsupported bootloader ABI is rejected.
- Signature, release compatibility, signed-size, and image-descriptor compatibility rejections happen before erasing the inactive slot. Full segment/entry-point/checksum validation happens after writeback but before pending-state commit.
- The bootloader independently refuses to boot a wrong-target or wrong-version image.
- Corrupt, unsigned, altered, truncated, or oversized manifests/images are rejected.
- A failed update leaves the last confirmed firmware bootable.
- The release service never offers a dev build to a stable customer device.
- CI exercises these cases and representative physical hardware confirms the recovery path.

## 12. Open decisions — do not guess yet

The following need measured hardware or manufacturing input:

- Final MCU and production board revision.
- LED strip voltage, current, density, colour temperature and dimming characteristics.
- Power supply and regulator topology.
- Whether the production MCU supports the required secure boot and flash encryption model.
- Exact production flash size and partition layout.
- Whether customers need multiple lamps/groups or remote access in the first product release.
- Whether a physical setup/reset button is included in the enclosure.

Until these decisions are made, keep the current classic ESP32 as the supported development target and do not prematurely add untested MCU families.

---

## Engineering principle

**One product repository, shared portable product logic, explicit hardware platforms, target-specific signed firmware, and fail-closed compatibility checks.**

We should add a new MCU as a new platform and board target—not as a fork, not as a permanent Git branch, and never by weakening compatibility checks to make a universal image appear to work.
