# Native ESP-IDF migration plan

**Active branch:** `experimental`  
**Target runtime:** native ESP-IDF C/C++  
**Initial hardware:** classic ESP32, ESP32-D0WD-V3 rev 3.1, 4 MiB flash  
**Framework baseline:** ESP-IDF v6.1.1 (stable; pin exactly and update deliberately)  
**Status:** migration approved; implementation and physical qualification pending

## Decision

The device firmware is moving from Rust `no_std` + `esp-hal` + Embassy + `esp-radio` to native Espressif ESP-IDF. The goal is to use the platform's maintained Wi-Fi, lwIP, HTTP, TLS, NVS, event loop, FreeRTOS and OTA facilities rather than maintaining a custom low-level network/runtime integration.

This is a full firmware-platform migration. The old Rust implementation is retained temporarily as a behavioral and protocol reference. It must not remain a second active device runtime or be mixed into the ESP-IDF application. It can be retired after the ESP-IDF replacement has passed the migration acceptance gates.

Use the latest stable ESP-IDF release at the migration baseline, not a development branch or release candidate. Pin the exact version in CI and developer setup. Revisit upgrades as deliberate, tested maintenance changes.

## Non-negotiable migration rules

1. Work only on `experimental`; do not modify `main` or `dev`.
2. Do not flash hardware, trigger OTA, deploy services, publish firmware/OTA releases, provision eFuses or change production signing keys without explicit approval.
3. Preserve the existing product behavior where it is sound, but do not mechanically port implementation bugs or unsafe API choices.
4. Keep board-specific facts (GPIO, flash, crystal, module, LED driver, revision) in an explicit profile. Unknown hardware must fail closed for firmware installation.
5. Treat a successful build or emulator run as necessary but not sufficient evidence of physical reliability.
6. Batch related changes, run CI to completion after each coherent push, inspect failures and fix them before further pushes.

## Architecture target

- **Runtime:** ESP-IDF FreeRTOS tasks, event loop and component model.
- **Connectivity:** `esp_wifi`, `esp_netif`, DHCP and DNS; explicit station reconnect state machine; setup AP only when onboarding/recovery requires it.
- **Provisioning:** Espressif provisioning facilities or a small captive portal built on ESP-IDF HTTP server. Preserve credential-only onboarding and safe replacement semantics. Do not keep the setup AP enabled during normal station operation.
- **Local control:** `esp_http_server`, bounded URI/body sizes, bounded handler work, explicit timeouts and correct HTTP methods. Require an authentication/pairing design before production; state-changing operations must not remain unauthenticated GET requests.
- **Persistence:** NVS with versioned schema, migration, factory reset and an explicit credential-protection plan. Do not enable irreversible flash/eFuse security features without separate approval and a recovery plan.
- **OTA transport:** ESP-IDF `esp_http_client` / TLS facilities for manifest and image transport; ESP-IDF OTA partition APIs for inactive-slot writes and boot selection. Use `esp_https_ota` only if its lifecycle fits the signed-manifest preflight and streaming requirements; otherwise use the lower-level supported APIs.
- **Firmware authorization:** retain signed manifest verification, product/board/MCU/flash/layout compatibility checks, image digest validation, inactive-slot installation, readback/image validation where supported, pending-image health confirmation and rollback. Select a vetted Ed25519 implementation compatible with the pinned IDF; do not assume the standard Mbed TLS build provides the required Ed25519 API.
- **Observability:** structured ESP-IDF logging, bounded diagnostics, heap/stack high-water measurements, watchdog coverage and meaningful health milestones.
- **Lamp output:** keep the driver behind a board/product interface until the warm-white strip and electrical driver are finalized.

## Flash and partition gate

The current physical prototype has 4 MiB flash. The historical partition layout reserves two 0x120000-byte (1.125 MiB) OTA slots, plus factory and data partitions. The previous Rust application image already occupied approximately 86% of an OTA slot.

Do not copy the old partition table blindly. First build a minimal ESP-IDF application and measure bootloader, partition table, app image, static RAM and runtime heap. Then design and validate a 4 MiB layout that can hold two independently bootable ESP-IDF images and required NVS/OTA metadata. If the native image cannot fit with safe headroom, stop and present options: reduce features, change partition strategy, or require a larger flash module for production. Do not silently remove A/B rollback.

The factory partition is not automatically an OTA slot. Partition offsets and sizes must be generated from or validated against one canonical board profile. CI must check alignment, overlap, flash bounds and app-slot capacity.

## Migration sequence and exit gates

### Phase 0 — project foundation
- Add a standalone ESP-IDF project under `firmware/esp-idf/`.
- Pin ESP-IDF v6.1.1 and build the classic ESP32 target in CI.
- Add a minimal boot application with version/build identity, reset reason and heap/stack diagnostics.
- Establish a reproducible 4 MiB partition-table build and image-size report.
- Keep Rust CI/reference intact during this foundation phase, but stop treating its package as the active firmware release.

**Exit:** clean CI build for `esp32`; partition geometry checks pass; image and memory budgets are recorded.

### Phase 1 — platform services
- Implement NVS initialization, versioned settings, migration and factory reset.
- Implement station Wi-Fi, reconnect/backoff, DHCP readiness and network event handling.
- Implement setup AP/provisioning, captive DNS/portal and safe credential replacement.
- Verify setup AP is disabled in normal station mode.
- Add deterministic host/unit tests for configuration and state transitions where possible.

**Exit:** repeated connect/disconnect, invalid credentials, router outage, credential replacement and reboot scenarios have bounded recovery behavior.

### Phase 2 — local control
- Port the existing dashboard and API behavior to ESP-IDF HTTP server.
- Replace mutating GET operations with explicit methods and validate inputs.
- Bound concurrent sessions, request sizes, handler time and memory.
- Add authentication/pairing before any production claim.
- Verify repeated requests, slow clients, disconnects and simultaneous polling.

**Exit:** dashboard remains responsive over sustained sessions without heap drift, task starvation or listener loss.

### Phase 3 — signed OTA and recovery
- Port the canonical manifest format and trust anchor into the ESP-IDF firmware and host release tooling.
- Verify manifest signature and all compatibility/version constraints before erasing the inactive slot.
- Download through bounded buffers; verify exact length and digest; validate the ESP image; activate only the inactive slot.
- Use ESP-IDF bootloader rollback/pending-verification behavior and explicit application health milestones.
- Add host tests and fault-injection tests for interrupted download, power loss, corrupted metadata/image, failed first boot and rollback.
- Review the current TLS certificate-verification policy explicitly. Do not silently weaken or silently change the documented trust model during porting.

**Exit:** host and emulator tests pass, then an explicitly authorized physical test completes manifest fetch, signature verification, image download, flash/readback, activation, health confirmation and rollback scenarios. Until that physical gate passes, OTA remains development-only.

### Phase 4 — product hardening
- Authenticate local control and define pairing/reset behavior.
- Define credential protection, Secure Boot/flash-encryption strategy and manufacturing provisioning/recovery. No eFuse changes without explicit approval.
- Measure 24/7 current, temperature, heap/stack high-water marks, watchdog behavior and reconnect stability.
- Finalize LED driver and board profile.
- Qualify all intended MCU/module/flash variants independently.

**Exit:** production readiness checklist signed off; only then consider retiring the Rust reference and promoting the ESP-IDF firmware.

## CI and release policy during migration

- Add an ESP-IDF-specific CI workflow pinned to the exact framework version and build target.
- CI must build, run static/config/partition checks, test portable logic, report app size and archive build evidence.
- Do not publish Rust flashing packages as if they were the active firmware once the ESP-IDF project becomes the primary development target.
- Do not publish ESP-IDF flashing artifacts or signed OTA releases automatically until the new build and release process is reviewed and explicitly enabled.
- Signed OTA publishing remains manual and requires explicit authorization.
- CI green is not permission to flash hardware.

## Known behavior to port from the Rust prototype

- Wi-Fi setup SSID format: `MoonLamp-Setup-xxxxxx`.
- Shared setup AP WPA2 password currently approved: `moonlamp-setup`. This is a prototype convenience and a known shared-secret risk; do not present it as production-grade device security.
- Captive portal address in AP mode: `192.168.4.1`.
- Station mode should not keep provisioning AP active.
- Save replacement credentials only after successful station association and DHCP; retain previous working credentials if replacement fails.
- Five consecutive failed station attempts should return the device to setup/recovery mode.
- Dashboard currently exposes lamp state, brightness, scene, device/network status and OTA status. Preserve its user experience while correcting its API security and HTTP semantics.

## Open design decisions

- Final production MCU/module, flash capacity, crystal and board revision source.
- Exact 4 MiB partition geometry after ESP-IDF image measurement.
- Ed25519 library/component and key rotation format for ESP-IDF.
- TLS server verification policy for OTA, revisited against the current documented threat model.
- NVS encryption / flash encryption / Secure Boot deployment and recovery strategy.
- Local dashboard authentication/pairing and customer factory-reset model.
- Final warm-white LED strip and driver interface.
