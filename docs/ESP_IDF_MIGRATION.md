# Moon Lamp product requirements and native ESP-IDF rebuild

**Active branch:** `esp-idf/rebuild`  
**Target platform:** native Espressif ESP-IDF, C/C++  
**Initial validation hardware:** classic ESP32, 4 MiB flash  
**Framework baseline:** ESP-IDF v6.1.1, pinned for reproducibility  
**Status:** rebuild approved; product requirements captured; implementation/qualification pending

## 1. The governing principle

This is a **requirements-led product rebuild**, not a port of the Rust firmware.

The previous Rust implementation is evidence about desired customer-visible behavior, product constraints, known failures and safety requirements. It is not an architectural specification. Do not preserve its task structure, modules, state machines, APIs, buffer sizes, partition assumptions, dependency choices, protocols or workarounds merely because they exist.

For every capability, first define:
1. What outcome the customer or product needs.
2. What failure modes must be handled.
3. What measurable acceptance criteria prove it works.
4. Then design the most natural ESP-IDF-native implementation.

Prefer official ESP-IDF components and documented framework patterns. Let ESP-IDF own its normal lifecycle: event loop, FreeRTOS tasks, Wi-Fi, esp-netif/lwIP, HTTP, TLS, NVS and OTA. Do not recreate Rust/Embassy abstractions in C.

## 2. Product requirements (framework-independent)

### PR-01 — Customer Wi-Fi onboarding
- A customer can configure the lamp's Wi-Fi without a serial console or development tools.
- On first boot or deliberate recovery, the lamp provides a discoverable setup experience with a captive portal or equivalent low-friction flow.
- The customer primarily supplies Wi-Fi credentials; the setup experience should not expose engineering controls.
- The device gives clear progress and failure feedback.
- Invalid credentials, unavailable routers and interrupted setup must recover without becoming permanently unreachable.
- Existing working credentials must not be destroyed merely because a replacement network failed to connect.
- Once normal station connectivity is established, unnecessary setup radio/services should be shut down to reduce attack surface and idle power.
- Setup access security must be appropriate for a commercial product. The old shared prototype password is not automatically a production requirement.

### PR-02 — Normal operation and remote control
- The lamp operates unattended for long periods (24/7 intended use).
- Customer control is over Wi-Fi.
- A customer can discover/reach the device without needing to know that its DHCP address may change. Evaluate mDNS and a robust fallback/discovery experience; do not assume every router/client supports multicast.
- The customer can view device status and control supported lamp behavior through a responsive local interface.
- Control must remain usable through transient network outages and recover without reboot loops.
- The local interface must be secure enough for the intended deployment; pairing/authentication and authorization are product requirements, not optional implementation details.
- UI and control behavior must be independent of the final LED electrical interface.

### PR-03 — Lamp behavior and hardware abstraction
- The product is expected to use a warm-white light source; exact strip and driver remain undecided.
- Keep the logical lamp model independent of GPIO, PWM, RMT, LEDC or a particular driver IC.
- Do not invent brightness ranges, scenes, fades or effects beyond product decisions that have actually been approved.
- Hardware-specific implementation belongs in an explicit board/product configuration.

### PR-04 — Persistent configuration
- Customer settings survive ordinary power loss and reboot.
- Configuration has a versioned schema and a deliberate migration/defaulting strategy.
- Interrupted writes must not leave settings corrupt or unrecoverable.
- Factory reset/recovery behavior must be documented.
- Wi-Fi credentials and other secrets require an explicit at-rest protection decision before production.

### PR-05 — Safe firmware updates
- Firmware can be updated remotely without requiring customer access to a serial port.
- A device must reject firmware intended for an incompatible product, MCU, silicon revision, flash size or partition layout.
- Firmware authorization must be cryptographically verifiable using a trusted signing key.
- The downloaded image must be checked for integrity and format before activation.
- Updates must use an inactive image area and retain a known-good recovery path.
- A candidate image must prove that it boots and reaches defined health milestones before it becomes permanent.
- Interrupted downloads, power loss, corrupt manifests/images and failed first boot must not permanently brick a device.
- Rollback must be automatic and observable.
- OTA transport must use an explicitly reviewed TLS trust policy. Never silently disable certificate verification to make a connection succeed.
- Development builds must not become production-eligible merely because they are hosted at a release URL.

### PR-06 — Compatibility and manufacturing
- The first known prototype is a classic ESP32 with 4 MiB flash. This is a validation target, not a promise that every future product uses the same MCU.
- Board identity and flash geometry must be explicit, verifiable and fail-closed when unknown.
- Production MCU/module, revision source, flash size, crystal, power design and LED driver remain subject to manufacturing confirmation.
- A single firmware repository may support multiple profiles, but each profile must be independently qualified.

### PR-07 — Reliability, diagnostics and power
- No unbounded heap growth, task starvation, watchdog loops or uncontrolled reconnect storms.
- Measure minimum free heap, task stack margins, uptime, reset causes, network recovery and OTA health.
- Diagnostics must be useful without flooding serial logs or exposing customer secrets.
- Measure current draw and temperature in realistic 24/7 conditions. Do not assume that Wi-Fi duty cycling is safe until the control/availability requirements are understood.
- The product must fail safely when the network is unavailable; lamp operation should not depend on cloud reachability unless explicitly required.

## 3. Non-functional quality gates

These values must be proposed and justified during design, then made measurable before physical qualification:
- Maximum boot-to-usable time.
- Wi-Fi association and recovery timeout/backoff behavior.
- Maximum setup/control HTTP request sizes and handler duration.
- Minimum steady-state and transient free-heap reserve.
- Task stack high-water reserve.
- Maximum idle and active current, and allowable enclosure temperature.
- OTA completion time and behavior under network interruption.
- Required continuous soak duration and acceptable reset/error rates.

Do not invent arbitrary numbers just to make CI green. Record the chosen limits and their rationale.

The current subsystem design notes are maintained alongside this requirements document. Connectivity and browser provisioning are specified in [CONNECTIVITY_PROVISIONING_DESIGN.md](CONNECTIVITY_PROVISIONING_DESIGN.md); implementation remains blocked on the explicit product/security decisions listed there.

## 4. Native ESP-IDF design process

For each subsystem, write a short design note before implementation:
- **Boot and product lifecycle:** use ESP-IDF startup, event loop and FreeRTOS conventions. Define explicit product states and recovery transitions.
- **Connectivity:** use native Wi-Fi and esp-netif/lwIP facilities. Choose station/AP provisioning behavior based on product UX, security and power requirements.
- **Provisioning:** evaluate ESP-IDF provisioning manager and native HTTP server options; choose the least custom solution that meets the customer experience.
- **Local UI/control:** use the native ESP-IDF HTTP server or a supported component. Define API semantics and security before implementing handlers.
- **Persistence:** use NVS with explicit schema/versioning and recovery behavior. Decide whether NVS encryption is required and how keys are provisioned.
- **OTA:** use ESP-IDF app-update/bootloader rollback facilities where they satisfy the product security model. Add a signed authorization envelope and compatibility preflight as required. Do not mechanically reproduce the old manifest or transport code without reviewing whether it is the right product protocol.
- **Security:** define threat model, key custody/rotation, local pairing, TLS validation, Secure Boot and flash encryption. Irreversible eFuse provisioning requires a separate approved manufacturing/recovery plan.
- **Lamp output:** define a small logical driver contract only after the electrical interface is known.

## 5. Flash, boot and update design

The current prototype has 4 MiB flash and its historical Rust partition map uses 1.125 MiB application slots. That is historical evidence only—not a mandatory ESP-IDF layout.

Design a partition table from ESP-IDF bootloader requirements, the chosen NVS/data model, required recovery behavior and measured native application size. Measure bootloader, partition table, app image and data partitions. Leave safe growth margin. Preserve A/B recovery if required by the product's OTA safety goals; if 4 MiB cannot support the desired design with adequate margin, present a hardware/feature/partition trade-off instead of silently weakening recovery.

A factory image, OTA slot, NVS partition and any calibration/data partitions must have clearly defined purposes. CI must validate alignment, overlap, flash bounds, bootloader compatibility and application capacity.

## 6. Rebuild phases and acceptance

### Phase A — product specification and ESP-IDF foundation
- Capture product requirements and unresolved decisions (this document).
- Create a clean native ESP-IDF project and pin a stable framework release.
- Build a minimal bootable app for the initial classic ESP32 target.
- Report chip identity, reset cause, flash size, app size, heap and task stack health.
- Design the partition layout based on measured ESP-IDF output, not the Rust layout.

**Exit:** reproducible CI build, valid partition geometry, measured size/memory baseline and reviewed ESP-IDF architecture note.

### Phase B — core product lifecycle and persistence
- Implement product lifecycle/state transitions using ESP-IDF conventions.
- Implement NVS schema, defaults, migration, atomic update behavior and factory reset.
- Test power loss/interrupted persistence and invalid/corrupt configuration.
- Define health and watchdog policy.

**Exit:** deterministic boot/recovery behavior and persistence tests.

### Phase C — customer connectivity and onboarding
- Implement normal station connectivity, reconnect and network-loss handling.
- Implement customer provisioning using the selected native ESP-IDF mechanism.
- Provide a low-friction setup UX and secure setup access.
- Evaluate hostname discovery plus fallback when mDNS is unavailable.
- Shut down provisioning services in normal operation when appropriate.

**Exit:** repeated router outage, bad credentials, credential replacement, AP recovery and reboot scenarios meet the agreed criteria.

### Phase D — local control experience
- Design the logical lamp model and API from product requirements.
- Build the dashboard and control service using native ESP-IDF components.
- Add pairing/authentication and authorization for mutating operations.
- Test slow clients, disconnects, concurrent requests and sustained polling.

**Exit:** customer control is responsive, secure and stable under sustained testing.

### Phase E — secure update lifecycle
- Design the update trust model and compatibility policy before coding.
- Use native ESP-IDF OTA/bootloader facilities where appropriate.
- Validate signed authorization, compatibility, image integrity and boot health before committing an update.
- Test interrupted transfer, power loss, malformed metadata, invalid signatures, wrong hardware, corrupt image, failed first boot and rollback.
- Keep development and production update eligibility separate.

**Exit:** automated tests and explicitly approved physical qualification demonstrate recoverable update behavior. No release publishing is implied by this gate.

### Phase F — product qualification
- Long-duration 24/7 soak tests.
- Network fault and power-cycle tests.
- Memory/stack/watchdog review.
- Current and thermal measurements in the actual enclosure.
- Security review and manufacturing/recovery plan.
- Qualification of every intended MCU/module/flash profile.

**Exit:** production readiness is reviewed and explicitly approved.

## 7. Use of the previous Rust implementation

The Rust repository is consulted only to discover:
- Customer-visible behavior already demonstrated.
- Product features and control capabilities previously requested.
- Known failure scenarios and operational constraints.
- Existing OTA safety goals and compatibility requirements.
- Prototype hardware facts and measured resource constraints.

It is **not** a source of architectural requirements. Do not translate Rust modules, Embassy tasks, custom TCP/HTTP lifecycle, buffer sizes, executor rules, error-handling patterns, dependency choices or workarounds into ESP-IDF equivalents by default.

When old behavior conflicts with a better product design, prefer the product requirement and document the intentional change. When a previous behavior is insecure or fragile, improve it rather than preserving it for compatibility.

## 8. Engineering and release safety

- Work only on `esp-idf/rebuild`; never change `main`, `dev` or `experimental` without explicit approval.
- Batch related changes into coherent commits; after each push, monitor CI to completion and address failures before the next push.
- No physical flashing, OTA deployment, production release, signing-key change or eFuse operation without explicit authorization.
- CI green is not physical qualification.
- Do not ask the user to edit project files locally.
- Keep the previous Rust source intact until the native ESP-IDF product has passed replacement and recovery gates. Retire it only as a separate reviewed cleanup.
