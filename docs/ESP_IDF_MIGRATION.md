# ESP-IDF Platform Migration Decision

**Status:** Accepted for implementation on `experimental`  
**Decision date:** 2026-12-29  
**Scope:** Replace the current `esp-hal + esp-radio + Embassy` platform foundation with Espressif ESP-IDF, retaining Rust for product logic and security policy.

## Decision

Move the Moon Lamp firmware to ESP-IDF as its platform foundation.

The current firmware is a `no_std` Rust application built on `esp-hal`, `esp-radio`, Embassy networking and a project-owned HTTP/TLS transport. This is a valid embedded Rust architecture, but it makes the product responsible for coordinating several low-level asynchronous components and their lifecycle behavior.

The product needs a dependable, maintainable 24/7 IoT foundation. ESP-IDF provides an integrated Espressif-supported C framework for Wi-Fi, lwIP networking, event handling, HTTP, TLS, NVS, partition management and OTA. The migration should use those native services rather than continue growing project-owned networking infrastructure.

Rust remains the application language. The preferred integration is the ESP-IDF Rust ecosystem:
- `esp-idf-sys` for ESP-IDF bindings and build integration.
- `esp-idf-hal` for hardware abstractions where useful.
- `esp-idf-svc` for Wi-Fi, HTTP, NVS and other service wrappers where their APIs meet requirements.
- Direct ESP-IDF C API calls through `esp-idf-sys` for critical capabilities when a wrapper is incomplete or imposes unsuitable behavior.

Important ecosystem qualification: ESP-IDF itself is Espressif's framework. The Rust `esp-idf-*` crates are community-maintained by esp-rs, not a paid-maintained Espressif Rust SDK. They can lag ESP-IDF releases and have limited hardware-in-the-loop coverage. Pin versions and test the exact combination used by this product. Do not describe the Rust wrappers as officially maintained by Espressif.

## Why this decision

The current stack requires the application to coordinate:
- Wi-Fi radio lifecycle and reconnect policy.
- Embassy network runner and socket lifecycle.
- Custom HTTP request parsing and response framing.
- TLS client lifecycle and HTTP redirect behavior.
- DHCP, captive DNS, mDNS and provisioning service tasks.

The dashboard has demonstrated one successful response followed by connection refusal on a subsequent request. Separately, OTA has reached GitHub HTTPS but failed while reading a redirected release response. Heap and stack work improved the firmware enough to reach these paths, but the remaining failures show that transport lifecycle complexity is consuming too much engineering effort.

ESP-IDF offers integrated native implementations for these responsibilities. The objective is to use its mature services and reduce custom platform code, not to promise that switching frameworks alone guarantees reliability.

## Target architecture

```
Rust product application
  ├── Lunar domain logic and product state
  ├── Configuration and provisioning policy
  ├── Dashboard/API handlers and authorization policy
  ├── OTA release policy and compatibility preflight
  ├── Ed25519 signature and image-digest verification
  └── Hardware-independent LED driver interface
          |
          v
ESP-IDF platform adapter (Rust)
  ├── Wi-Fi station + provisioning AP lifecycle
  ├── ESP-IDF event loop and reconnect handling
  ├── ESP-IDF HTTP server
  ├── ESP-IDF HTTP client + verified TLS
  ├── ESP-IDF NVS / flash partition APIs
  ├── ESP-IDF OTA partition and boot selection APIs
  └── ESP-IDF timers / task supervision
          |
          v
ESP-IDF + FreeRTOS + lwIP + mbedTLS + ESP32 hardware
```

The application should depend on project-owned traits/interfaces rather than ESP-IDF service types wherever practical. This preserves testability and leaves room for future MCU/profile changes without spreading platform-specific APIs through product logic.

## Non-negotiable behavior to preserve

1. Keep the existing product identity, board-profile and partition-layout validation. Runtime-detected chip variant, silicon revision and flash identity must still gate compatibility.
2. Keep the physical board-revision gate. Unknown physical revision must continue to block OTA; do not substitute a compile-time profile value.
3. Keep Ed25519 signed release metadata verification, image digest verification and ESP image validation.
4. Keep A/B OTA, pending-candidate tracking, first-boot confirmation and rollback behavior. Revalidate all transitions against the ESP-IDF bootloader actually selected.
5. Use verified HTTPS for external OTA traffic. Certificate-chain and hostname verification must be enabled with a documented trusted-root strategy. Never carry forward the current trust-all/unverified TLS mode.
6. Do not use the generic `esp_https_ota` one-call installer if it bypasses the project's signed-manifest preflight or image validation. ESP-IDF HTTP/TLS and OTA partition APIs may provide transport and flash primitives while the Rust transaction remains authoritative.
7. Keep development and production trust domains separate. No production channel, release publishing, eFuse provisioning or deployment is enabled by this migration.
8. Preserve Wi-Fi onboarding behavior: setup AP SSID `MoonLamp-Setup-xxxxxx`, shared setup password `moonlamp-setup`, captive DNS/DHCP and browser portal. Save replacement credentials only after successful station association and DHCP; retain old credentials on failure.
9. No physical flashing or OTA activation is performed by CI or migration automation.

## Flash and memory constraints

The current target prototype has 4 MiB flash. Its existing A/B application slots are each 0x120000 bytes (1,179,648 bytes); the latest observed image was approximately 1,016,144 bytes, or 86.14% of a slot.

This is a major migration gate. An ESP-IDF build may be larger than the current `no_std` image. Do not assume the current partition table can accommodate it. First build a minimal ESP-IDF Rust image for the classic ESP32 and measure:
- bootloader, partition table and application image sizes;
- static DRAM, IRAM, RTC memory and available heap;
- minimum free heap under Wi-Fi station mode;
- peak heap during AP provisioning, dashboard requests and TLS/OTA;
- task stack high-water marks;
- image headroom within both OTA slots.

Do not shrink OTA slots, remove rollback, reduce security checks or change flash offsets just to make the first build fit. If the existing 4 MiB layout cannot provide safe headroom, evaluate a larger-flash production module as a hardware/product decision. Keep the current board as a development target only if its limits can be handled safely.

## Migration sequence

### Phase 0 — Freeze and preserve the known baseline

- Keep the existing `firmware/rust` implementation intact as the reference until the new platform passes acceptance.
- Keep all work on `experimental`; do not modify `main` or `dev`.
- Record the current board profile, partition table, toolchain, bootloader, image size, and known physical behavior.
- Do not publish signed OTA assets or flash hardware.

### Phase 1 — Minimal ESP-IDF Rust platform proof

Create an isolated `firmware/esp-idf` application with a pinned ESP-IDF version and pinned Rust wrapper versions. Build for the existing classic ESP32 target first.

The first image should only:
- boot reliably and report chip/flash identity;
- initialize ESP-IDF event loop and Wi-Fi;
- connect to a configured test network;
- expose a minimal native ESP-IDF HTTP server;
- report heap and task stack high-water marks.

CI must build this image and enforce image-size reporting. It must not flash or deploy it.

**Exit gate:** reproducible CI build; known ESP-IDF and wrapper versions; measured binary and memory footprint; no impact on the existing firmware artifacts.

### Phase 2 — Product services and onboarding

Port Wi-Fi configuration, provisioning AP, captive DNS/DHCP, mDNS and dashboard using ESP-IDF services. Preserve the existing customer-visible onboarding contract and credential transaction rules.

Use the native HTTP server and event-driven Wi-Fi state management. Add host tests for policy/state logic and integration tests for request handling where feasible.

**Exit gate:** repeated dashboard requests, concurrent polling, client disconnects, reconnects and AP-to-station transitions behave correctly in automated tests; bounded heap and stack measurements are recorded.

### Phase 3 — Storage and hardware adapters

Port NVS/flash access behind project-owned storage interfaces. Preserve independent settings, credential and OTA state domains, migration rules, readback verification and power-loss recovery requirements.

Implement board identity and hardware adapters using ESP-IDF APIs, while retaining the same fail-closed identity semantics.

**Exit gate:** storage migration and power-cut tests pass; runtime partition validation matches the canonical board profile; no OTA metadata can be erased by ordinary preference writes.

### Phase 4 — Signed OTA over ESP-IDF transport

Use ESP-IDF's verified HTTP/TLS client and partition APIs. Keep Rust in charge of signed metadata, device compatibility, image digest, image-format validation, target selection and transaction state.

Use native OTA APIs only after proving their boot-selection and rollback semantics match the existing safety model. Explicitly test redirects, DNS failures, TLS verification failures, truncated downloads, timeouts, flash errors, power loss and candidate rollback.

**Exit gate:** complete automated download-to-boot state-machine and fault-injection tests; verified TLS; measured peak memory; preserved physical board-revision gate. No OTA release is published as part of this gate.

### Phase 5 — Product qualification

Only after CI and emulator tests pass, prepare a separately approved physical test plan. Hardware tests must cover cold boot, repeated dashboard use, Wi-Fi loss/recovery, AP recovery, 24/7 soak, brownout/power-cut behavior, thermal behavior and OTA rollback.

Do not retire the old implementation or change the production branch until the new firmware passes the complete acceptance matrix.

## Versioning and supply chain

- Pin the ESP-IDF release, Rust toolchain, `esp-idf-sys`, `esp-idf-hal` and `esp-idf-svc` versions.
- Record the ESP-IDF commit/release and sdkconfig used to produce every artifact.
- Use immutable GitHub Action references and reproducible build inputs.
- Keep the ESP-IDF component configuration and partition table generated or validated from the canonical board profile.
- Treat changes to ESP-IDF, bootloader, partition layout or OTA APIs as security-sensitive migrations requiring explicit review.

## References

- ESP-IDF framework: https://github.com/espressif/esp-idf
- ESP-IDF Rust ecosystem: https://github.com/esp-rs/esp-idf
- ESP-IDF Rust crate versions: https://crates.io/crates/esp-idf-svc
- ESP-IDF HTTPS OTA: https://docs.espressif.com/projects/esp-idf/en/stable/esp32/api-reference/system/esp_https_ota.html
- ESP-IDF security guidance: https://docs.espressif.com/projects/esp-idf/en/latest/esp32/security/security.html
- Rust ESP-IDF target support: https://doc.rust-lang.org/rustc/platform-support/esp-idf.html

## Final acceptance rule

ESP-IDF becomes the product platform only after the new implementation demonstrates correct behavior, memory/flash headroom and OTA safety on the target hardware. The migration is not complete merely because a minimal example compiles or a dashboard page loads once.
