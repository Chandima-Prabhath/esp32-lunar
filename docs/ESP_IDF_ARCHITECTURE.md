# Native ESP-IDF architecture proposal

**Status:** requirements-led architecture; native ESP-IDF station-only foundation builds in CI  
**Active branch:** `esp-idf/rebuild`  
**Framework baseline:** ESP-IDF v6.1.1, pinned in the CI container  
**Initial target:** classic ESP32 prototype, 4 MiB flash

## 1. Design rules

This is a native ESP-IDF product implementation. Use the framework's Wi-Fi driver, default event loop, `esp_netif`, lwIP, FreeRTOS, NVS, HTTP server, TLS and OTA APIs directly. Avoid a second framework layered over ESP-IDF and avoid wrapping every ESP-IDF API in a generic abstraction.

Keep the application structure small and responsibility-led:
- **Product model:** desired lamp state and validated product settings; no GPIO or networking assumptions.
- **Board support:** chip/board identity, flash facts, and the eventual LED electrical driver.
- **Connectivity:** ESP-IDF Wi-Fi and network-interface lifecycle, reacting to native events.
- **Provisioning:** temporary customer setup experience.
- **Control service:** local dashboard/API and authorization.
- **Configuration:** versioned persistent product and network settings.
- **Update service:** update policy and user-visible progress, delegating transfer/flash/boot selection to ESP-IDF.
- **Diagnostics:** reset reason, health milestones, bounded logging and runtime measurements.

These are ownership boundaries, not a mandate to create one FreeRTOS task per item. Start with `app_main`, ESP-IDF components and event handlers. Add application tasks only for work that genuinely needs independent blocking execution. Event callbacks must stay short; defer long work to an appropriate task or framework API.

## 2. Boot and product lifecycle

Use ESP-IDF startup and the default event loop. Initialize only the platform services required for local lamp operation and diagnostics. A network failure must not prevent the lamp from operating.

The product lifecycle should distinguish outcomes, not mirror the old firmware's state machine:
1. Platform initialization and configuration load.
2. Lamp output initialization (when the electrical driver is selected).
3. Network startup decision: normal station attempt or customer setup.
4. Local control service available when station networking is usable.
5. OTA candidate health validation, if the bootloader reports a pending image.
6. Normal unattended operation with bounded recovery.

A failed Wi-Fi association is a connectivity condition, not a reason to reboot the whole device. Watchdogs should detect genuinely stalled execution, not ordinary router outages.

## 3. Connectivity and customer provisioning

### Normal operation

Use native `esp_wifi`, `esp_netif` and event-loop behavior. Wait for the station IP event before declaring IP connectivity or starting services that require an address. Treat disconnect and got-IP events as lifecycle boundaries: close or recreate affected network sessions as appropriate, then reconnect with bounded backoff. Do not run an independent TCP/IP stack or custom socket lifecycle.

Use station mode during ordinary operation. Do not keep a setup AP, captive DNS service or provisioning endpoint alive after successful onboarding unless a documented recovery action requires it. This is both an attack-surface and power decision; actual current must be measured before choosing any Wi-Fi sleep policy.

### Provisioning

Use ESP-IDF's native SoftAP, `esp_http_server`, and captive-portal facilities for the initial browser-only, credentials-focused UX. ESP-IDF v6.1.1 includes a captive-portal example that combines the native HTTP server with DNS redirection and also demonstrates DHCP Option 114 (the standardized captive-portal API URI). This is a closer fit than the unified provisioning manager's protocomm/mobile-app-oriented workflow. Keep the page and API small and local; do not build a general-purpose web framework. Revisit the unified provisioning manager only if a native companion-app flow becomes a real product requirement.

The captive portal is an onboarding transport, not a credential-security design by itself. Before implementation, choose per-device SoftAP authentication and onboarding authorization; never reuse the old shared prototype password. Limit concurrent clients, validate the candidate credentials by joining the customer network and obtaining DHCP, and do not expose setup endpoints during normal operation.

Provisioning must:
- identify the device with a unique, non-secret label;
- use per-device or otherwise securely authorized setup access, not the shared prototype PSK;
- accept only the customer configuration needed for network access;
- validate credentials and attempt association plus DHCP before replacing the active saved credentials;
- retain the last working credentials when a replacement attempt fails;
- terminate setup services after successful onboarding;
- provide a deliberate, documented recovery/factory-reset entry point.

Keep candidate credentials separate from active credentials until the new station connection has obtained an IP address. Do not log passwords or return them in status responses. Use RAM-only Wi-Fi driver credential storage if the application is responsible for the authoritative, transactional NVS copy; verify this against the selected ESP-IDF provisioning flow before implementation.

BLE provisioning is not the default: Espressif documents a materially larger runtime memory cost for BLE provisioning. Reconsider only if a dedicated mobile-app experience becomes a product requirement.

A dedicated design note records the proposed lifecycle, browser flow, transactional credential replacement, security boundaries, fault matrix and measurable acceptance targets: [Connectivity and browser provisioning design](CONNECTIVITY_PROVISIONING_DESIGN.md). The station-only runtime slice is implemented and CI-validated; customer provisioning remains blocked on the open product/security decisions in that note. The hardware test sequence is documented in [Connectivity hardware qualification plan](CONNECTIVITY_HARDWARE_QUALIFICATION.md).

## 4. Local control and discovery

Use ESP-IDF's `esp_http_server` for the browser dashboard if it meets measured concurrency and memory needs. Use the ESP Local Control component as a candidate for authenticated property/API access; validate its transport, security and client integration before selecting it. Do not expose the old unauthenticated, state-changing GET endpoints.

The control contract should use explicit read operations and authenticated state-changing methods. Define:
- pairing/ownership and credential recovery;
- authorization for read versus write operations;
- bounded request body, header and connection limits;
- safe behavior on slow/disconnected clients;
- idempotent state updates and clear error responses;
- no secrets in logs, HTML, diagnostics or status payloads.

The dashboard should expose only approved customer features. The old prototype displayed power, brightness, three scenes, device/network status and OTA progress. These are candidate product features, not automatically approved behavior; brightness semantics, scene behavior and the final lamp controls need product confirmation before implementation.

Use Espressif's maintained `espressif/mdns` component for `moonlamp-<device-id>.local` discovery. mDNS is best-effort because multicast support varies across client devices and routers. A fallback must be selected and tested before customer release. Candidates include a companion onboarding view that reports the current IP, router DHCP-client naming, or a local discovery mechanism; do not claim any one is universally reliable.

The detailed local-control proposal covers the API contract, authorization/ownership, transport threat model, browser request limits, mDNS and fallback discovery, and acceptance tests: [Local control and device discovery design](LOCAL_CONTROL_DESIGN.md). Do not expose a mutating endpoint until the authentication and transport decisions in that note are approved.

## 5. Persistence

Use ESP-IDF NVS rather than a custom flash journal. Define a small versioned schema and separate namespaces/keys for:
- active Wi-Fi credentials;
- pending replacement credentials, if needed during onboarding;
- customer lamp preferences;
- pairing/ownership metadata;
- update bookkeeping only where ESP-IDF boot metadata does not already provide the required truth.

Use NVS transactions/commit semantics and power-cut tests. Schema migration must be explicit and preserve valid user settings. Corrupt or unknown-version data must lead to safe defaults and a recoverable setup path, not a boot loop.

Credential-at-rest protection is a production requirement. For classic ESP32 on ESP-IDF v6.1.1, the documented NVS key-protection scheme stores XTS keys in a dedicated `nvs_keys` partition protected by Flash Encryption; Flash Encryption is therefore a prerequisite for this scheme. Design NVS encryption, Flash Encryption, Secure Boot v2 and manufacturing key provisioning together. Do not invent a software-only obfuscation layer or burn eFuses during development. The proposed 4 MiB split and reserved key partition are documented in [4 MiB flash layout and NVS partition proposal](FLASH_LAYOUT_DESIGN.md).

The persistence proposal defines versioned records, credential replacement semantics, schema migration, corruption recovery, partition separation and key protection: [Persistent configuration and NVS design](PERSISTENCE_DESIGN.md). The current 24 KiB NVS partition remains provisional until system/product data separation and encryption overhead are measured.

## 6. OTA and firmware trust

Prefer ESP-IDF's native OTA partition APIs and `esp_https_ota`, with normal TLS server validation enabled. Never repeat the old choice to disable certificate/hostname validation.

Use two OTA application slots and the OTA data partition for recoverable updates. Enable bootloader application rollback. Confirm a pending candidate only after defined application health checks, including essential local product startup and the ability to run the device without relying on cloud services.

Separate three checks:
1. **Transport identity:** HTTPS validates the server certificate/hostname.
2. **Firmware authenticity:** production Secure Boot v2 validates signed application images against the device's trusted boot key.
3. **Product compatibility:** a signed release manifest or equivalent authenticated metadata binds the image to product, board profile, supported chip/revision range, flash/layout requirements and release channel.

The ESP image header already carries some chip/revision and security-version information; use native checks where they are sufficient. Add custom compatibility metadata only for product constraints not represented by the ESP image format. Do not carry over the old Ed25519 envelope by default: align signing and release tooling with the selected Secure Boot v2 strategy and supported classic-ESP32 cryptography.

Anti-rollback is separate from ordinary rollback. Hardware eFuse anti-rollback is irreversible and must remain disabled until the security-version policy, rollback implications, recovery path and manufacturing process are approved. Development images must not be production-eligible.

## 7. Board identity and partition strategy

The classic ESP32 4 MiB board is the first validation profile, not the permanent product definition. The profile must state expected chip family/variant and revision range, flash size, board revision evidence, crystal and relevant electrical capabilities. Runtime identity checks must fail closed for an unsupported target.

The active CI build uses a custom partition table in 'firmware/esp-idf/partitions.csv'. The current 4 MiB candidate is:
- 'nvs': 24 KiB at '0x11000', reserved for ESP-IDF/system-owned NVS;
- 'otadata': 8 KiB at '0x17000';
- 'phy_init': 4 KiB at '0x19000';
- 'ota_0' and 'ota_1': 1700 KiB each, at '0x20000' and '0x1D0000';
- 'nvs_product': 32 KiB at '0x379000', reserved for customer settings, credentials and ownership metadata;
- 'nvs_keys': 4 KiB at '0x381000', marked 'encrypted' for the ESP32 NVS key-protection scheme;
- 504 KiB remains unallocated at the end of flash.

The custom table preserves both OTA slot offsets/sizes and the '0x10000' partition-table offset. CI decodes and validates every partition's name, type, subtype, offset, size and flags, checks overlap and the 4 MiB boundary, verifies both OTA slots, and asserts the exact unallocated reserve. The 'nvs_keys' entry is reserved only: Flash Encryption and NVS encryption are not enabled in this build, so no data-at-rest confidentiality is provided. The 32 KiB product NVS size is a starting candidate pending record sizing, encryption overhead and migration/power-cut tests. The current bootloader must be remeasured with the final security configuration; Secure Boot V2 has a documented 48 KiB ceiling (signature excluded). A/B OTA recovery remains mandatory unless an explicitly reviewed product decision replaces it. If 4 MiB cannot hold two adequately sized native app slots plus required data/security partitions with growth margin, report the trade-off and consider a larger-flash module rather than silently shrinking safety margins.

## 8. Lamp output boundary

The logical lamp model must not know about GPIO numbers, LEDC channels, PWM frequency, RMT or a driver IC. The warm-white strip and electrical interface are not finalized. Keep output disabled or represented as a test/simulation backend until the actual driver is selected and electrically reviewed. Do not invent board pin assignments.

## 9. Phase-A build and measurement plan

Before expanding networking or implementing OTA:
- pin an exact ESP-IDF release/toolchain and component dependencies;
- create the smallest native project for the classic ESP32 target;
- build against the prototype's actual 4 MiB flash configuration and two-slot OTA candidate;
- compile and report app/bootloader/partition sizes;
- report reset reason, chip/revision, detected flash size and app descriptor;
- measure free/minimum heap and task stack high-water marks at defined checkpoints;
- validate partition CSV geometry and image fit in CI;
- confirm reproducible clean builds in CI.

Then implement one subsystem at a time against its own design note and acceptance tests. CI should be path-filtered so documentation-only changes do not run firmware builds. No build artifact should be automatically flashed, deployed or published as a production/OTA release.

## 10. Phase-A baseline (2026-12-29)

The native ESP-IDF v6.1.1 CI build for the classic ESP32 4 MiB target passed with the reviewed two-slot OTA layout and bootloader application rollback enabled.

Generated partition table:

| Name | Type/subtype | Offset | Size |
|---|---|---:|---:|
| `nvs` | data/nvs | `0x11000` | 24 KiB |
| `otadata` | data/ota | `0x17000` | 8 KiB |
| `phy_init` | data/phy | `0x19000` | 4 KiB |
| `ota_0` | app/ota_0 | `0x20000` | 1700 KiB |
| `ota_1` | app/ota_1 | `0x1D0000` | 1700 KiB |

Measured image sizes from CI:

- Application binary: `0xBE790` bytes (780,176 bytes); the CI image-size report totals 780,060 bytes before binary padding.
- Smallest OTA app slot: `0x1A9000` bytes (1,740,800 bytes); current image leaves `0xEA870` bytes free (960,624 bytes, approximately 55%).
- Bootloader binary: `0x6580` bytes (25,984 bytes); `0x8A80` bytes remain before the partition table at `0x10000`.
- The current bootloader is 23,168 bytes below the documented 48 KiB Secure Boot V2 size ceiling, excluding signature allowance.

The earlier compile-only baseline used the default 2 MiB flash setting and a single 1 MiB factory app; it was not representative of the prototype or OTA design. The current CI validator decodes the actual generated partition-table binary and guards the reviewed geometry, OTA metadata, 4 MiB flash boundary, app fit and bootloader size budget.

This remains a development baseline, not production qualification. Secure Boot, Flash Encryption, production signing, eFuse changes, deployment, full OTA implementation and physical recovery testing remain disabled/outstanding.

## 11. Decisions still open

These require product/security decisions, not speculative code:
- recovery input and per-device setup-secret manufacturing/protection;
- setup transport threat model and open-network policy;
- exact browser provisioning UX and per-device setup authorization;
- local-control pairing and ownership-transfer/reset experience;
- dashboard feature set and precise brightness/scene semantics;
- fallback device discovery when mDNS is unavailable;
- final LED strip, driver and electrical design;
- production module/flash size and board-revision identity source;
- Secure Boot/Flash Encryption/NVS encryption manufacturing and recovery plan;
- final system/product NVS partition split and capacity;
- whether a factory app is worth its flash cost;
- numerical boot, reconnect, heap, stack, current, thermal, OTA and soak-test acceptance limits.

## 12. Official ESP-IDF references

The design above is based on the ESP-IDF v6.1.1 documentation. Verify API details against the pinned release during implementation.

- [Wi-Fi driver overview and event lifecycle](https://docs.espressif.com/projects/esp-idf/en/stable/esp32/api-guides/wifi-driver/overview.html)
- [Captive portal example (HTTP server, DNS redirect and DHCP Option 114)](https://github.com/espressif/esp-idf/tree/v6.1.1/examples/protocols/http_server/captive_portal)
- [Unified provisioning](https://docs.espressif.com/projects/esp-idf/en/v6.1.1/esp32/api-reference/provisioning/provisioning.html)
- [HTTP server](https://docs.espressif.com/projects/esp-idf/en/stable/esp32/api-reference/protocols/esp_http_server.html)
- [ESP Local Control](https://docs.espressif.com/projects/esp-idf/en/stable/esp32/api-reference/protocols/esp_local_ctrl.html)
- [mDNS component](https://docs.espressif.com/projects/esp-idf/en/stable/esp32/api-reference/protocols/mdns.html)
- [NVS encryption](https://docs.espressif.com/projects/esp-idf/en/stable/esp32/api-reference/storage/nvs_encryption.html)
- [OTA and application rollback](https://docs.espressif.com/projects/esp-idf/en/stable/esp32/api-reference/system/ota.html)
- [ESP HTTPS OTA](https://docs.espressif.com/projects/esp-idf/en/stable/esp32/api-reference/system/esp_https_ota.html)
- [ESP32 security overview](https://docs.espressif.com/projects/esp-idf/en/stable/esp32/security/security.html)


## 13. Station connectivity and status interface (2026-12-29)

The native station-only connectivity slice now builds in CI on ESP-IDF v6.1.1. It uses the default event loop, station netif and Wi-Fi driver, retains application-owned NVS as the persistent credential source, and reconnects with a bounded retry delay.

The public connectivity component exposes a read-only status snapshot:
- `STOPPED`: station lifecycle not started;
- `CONNECTING`: initial station connection is in progress;
- `ONLINE`: IPv4 has been acquired; this does not imply WAN/Internet reachability;
- `RECONNECTING`: the station has disconnected and recovery is in progress.

State reads and updates use a short SMP-safe critical section. This is an application-facing lifecycle indicator, not a second network stack or independent state machine. The ESP-IDF Wi-Fi and IP events remain the source of truth.

CI validation for commit `5cf6590` passed:
- host credential-record tests with address/undefined-behavior sanitizers;
- native classic-ESP32 build;
- generated partition geometry and image-budget validation;
- application image: 779,568 bytes;
- smallest OTA slot: 1,740,800 bytes, leaving 961,232 bytes of headroom;
- bootloader image: 25,984 bytes.

The documentation-only follow-up added the hardware qualification plan. No hardware has been flashed or tested. The station implementation remains compile-validated, not hardware-qualified.
