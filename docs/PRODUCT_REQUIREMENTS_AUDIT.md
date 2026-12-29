# Product requirements audit — legacy firmware evidence

**Purpose:** extract customer outcomes, risks and prototype facts from the previous implementation without adopting its architecture.  
**Reference implementation:** `firmware/rust/` on `esp-idf/rebuild`.  
**Rule:** this document records evidence and decisions to revisit; it is not a porting checklist.

## 1. Customer-facing capabilities observed

| Area | Evidence in prototype | Treatment in native rebuild |
|---|---|---|
| First-time Wi-Fi setup | Device-specific setup SSID, browser portal, credentials-only form | Preserve the low-friction outcome; redesign security and choose the native provisioning mechanism |
| Network recovery | Retries station connection and reopens setup after repeated failures | Preserve recoverability; define policy from customer experience and measured behavior |
| Credential replacement | Candidate network is tested before replacement credentials become authoritative | Preserve this safety property |
| Normal operation | Setup AP is disabled after station connectivity | Preserve reduced exposure; validate exact shutdown point |
| Local control | Browser dashboard with power, brightness, scenes and device/network/OTA status | Candidate features; confirm desired customer controls before implementation |
| Discovery | Device-specific `.local` hostname | Keep hostname discovery as one option; add a tested fallback |
| OTA | Signed metadata, compatibility checks, inactive slot, digest/readback and rollback tests | Preserve authenticity, compatibility and recoverability outcomes; redesign with ESP-IDF-native OTA and production trust |
| 24/7 behavior | Always-on Wi-Fi/network operation was intended | Measure actual current, thermal behavior and reliability before choosing radio power policy |

## 2. Security defects and prototype-only choices

### Shared setup credential

The setup AP password `moonlamp-setup` is identical across devices. Anyone who learns it and is within radio range can join a lamp while provisioning is enabled. Do not carry this credential into production. Select per-device setup authorization, with a usable recovery and factory-reset process.

### Unauthenticated local control

The old local API is available over plain HTTP and changes lamp state through GET routes. Any host with access to the same LAN may issue those operations. The new product needs explicit pairing/ownership, authorization for mutations, safe HTTP semantics and bounded request handling. Do not expose the old API or port-forward it.

### OTA transport trust

The previous project deliberately disabled TLS server-certificate and hostname verification, relying on signed metadata as the firmware authorization boundary. That decision weakens server identity and permits impersonation/denial/replay opportunities. The native rebuild must use validated HTTPS and a production firmware authenticity chain. Signed compatibility metadata remains useful if native image metadata does not express all product constraints.

### Credential storage

The old implementation stores Wi-Fi credentials without encryption at rest. Production must decide and qualify Secure Boot, Flash Encryption and NVS encryption together with manufacturing key provisioning and recovery. Do not add ad-hoc encryption with a key stored beside the data.

### Factory reset and ownership

A physical credential-erasure/factory-reset interaction was not defined. Define how a customer recovers a lamp, how ownership/pairing is cleared, and how accidental resets are prevented. The BOOT button's previous OTA role is not a requirement.

## 3. Hardware evidence and limits

- First physical target: classic ESP32 prototype, ESP32-D0WD-V3 revision 3.1, 4 MiB flash.
- The existing profile records a 40 MHz crystal; this must be checked against the actual board/module BOM and physical measurements before manufacturing qualification.
- ESP32-S3 is only a previous compile/emulator portability target, not approved production hardware.
- Warm-white LED strip is the likely product direction, but strip voltage/current and driver interface remain undecided.
- Do not infer LED GPIO, driver topology, thermal limits, production MCU, module or flash capacity from the old firmware.
- The historical app slots are 0x120000 bytes. This is not a native ESP-IDF capacity requirement.

## 4. Previous failures that inform tests, not architecture

| Observed issue | New acceptance test |
|---|---|
| Rust/Embassy HTTP listener became unavailable after a request and needed custom socket lifecycle recovery | Repeated sequential and concurrent requests, slow clients, disconnects and long-duration HTTP service tests using ESP-IDF HTTP server |
| Earlier Wi-Fi initialization exhausted the available heap; later tuning made it connect | Measure minimum heap and stack through boot, Wi-Fi association, dashboard load and OTA; avoid tuning around the old allocator/task design |
| OTA transfer experienced HTTPS redirect/TLS transport failures | Test real certificate/hostname validation, redirect policy and full device-side transfer on each qualified network |
| mDNS did not resolve reliably on some Linux/client networks | Test supported client/router matrix and document a fallback discovery path |
| 4 MiB flash constrains app/OTA/data layout | Measure native image and bootloader first; validate partition bounds and growth margin |

These failures do not prove ESP-IDF will exhibit the same problems. They define scenarios the replacement must explicitly test.

## 5. Candidate customer behavior to confirm

The old dashboard contains power, brightness (0–100), and three named scenes (steady, breathing, pulse). The old page also exposes firmware/network status and an update action. These are not all approved product requirements. Confirm which controls belong in the client product, whether scenes are desired for a warm-white lamp, and whether OTA should be customer-initiated, automatic, or service-controlled.

The old onboarding page requests SSID and password only. Preserve that simplicity. Do not expose board details, logs, engineering configuration or update controls in customer setup.

## 6. Evidence boundary

The following are not to be copied as design decisions:
- Rust crates/modules, Embassy task structure or async executor behavior;
- custom TCP/HTTP parsing, fixed socket buffers and retry loops;
- old partition offsets, app slot sizes and custom flash journals;
- old manifest schema, cryptographic algorithm or OTA transport implementation;
- old setup password, API routes, BOOT-button behavior or custom mDNS responder;
- LED simulation timing or GPIO assumptions.

Each replacement design must start from customer outcomes, threat model, ESP-IDF capabilities and measured target constraints.
