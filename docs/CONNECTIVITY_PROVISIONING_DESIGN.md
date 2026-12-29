# Connectivity and browser provisioning design

**Status:** proposed subsystem design; implementation not started  
**Platform:** native ESP-IDF v6.1.1, classic ESP32 prototype  
**Scope:** station connectivity, customer setup AP/captive portal, recovery, and lifecycle integration  
**Out of scope:** local dashboard/API, cloud connectivity, OTA transport, LED control

## 1. Design objectives

1. A customer can configure Wi-Fi using an ordinary phone or computer browser. No serial console, development tool, or companion app is required.
2. Normal operation uses the customer's 2.4 GHz Wi-Fi network in station mode.
3. A router outage is a connectivity fault, not a product boot fault. The lamp must remain operational and must not reboot because Wi-Fi is unavailable.
4. Setup services exist only while onboarding or deliberate recovery is in progress.
5. A failed replacement network must never destroy the last known working credentials.
6. Reconnection is bounded, observable and does not create a rapid retry storm.
7. Network services only advertise the device as reachable after a usable IP configuration exists.
8. The design uses ESP-IDF's Wi-Fi driver, default event loop, esp-netif and lwIP. No parallel TCP/IP stack or custom network manager.

## 2. Recommended lifecycle

Treat the following as product-level conditions derived from ESP-IDF events, not as a new framework state machine. ESP-IDF owns radio, DHCP, netif and protocol lifecycles.

| Product condition | Entry condition | Required behavior |
|---|---|---|
| Unprovisioned | No valid active Wi-Fi credentials | Start secured setup AP, DHCP, captive DNS and minimal HTTP portal |
| Connecting | Active credentials exist and station startup begins | Station mode; bounded association/DHCP attempt; lamp remains usable |
| Online | Station has acquired a valid IP configuration | Start/reconcile local control services and discovery; stop setup services |
| Reconnecting | Station disconnect or IP loss | Withdraw network availability; let ESP-IDF reconnect under bounded backoff; keep lamp running |
| Setup/recovery | Explicit customer recovery action, or first-time provisioning | Start setup AP and portal; do not erase active credentials |
| Candidate validation | Customer submits replacement credentials | Keep candidate separate; associate and obtain DHCP before committing |
| Candidate rejected | Candidate association/DHCP fails or times out | Discard candidate; restore previous active credentials; remain recoverable |

### Normal station behavior

- Start station mode only when valid active credentials are present.
- Treat `WIFI_EVENT_STA_CONNECTED` as link association only. Do not mark the product online or start address-dependent services yet.
- Treat `IP_EVENT_STA_GOT_IP` as the point at which IPv4 network services may start or be reconciled.
- Treat station disconnect and IP-loss events as invalidating network reachability. Stop or update discovery and any service state that depends on the old address.
- Reconcile the HTTP server and mDNS service idempotently after IP acquisition. A DHCP address change must not leave stale discovery records.
- A router outage must not restart the whole product or the lamp-output subsystem.
- Use bounded exponential retry delay with jitter. A proposed sequence is 1, 2, 4, 8, 16 seconds, then a 30-second ceiling. Reset the delay after a stable connection. Confirm actual ESP-IDF reconnect behavior and avoid running two independent retry loops.
- Do not automatically expose a setup AP just because a customer's router is temporarily unavailable. The default proposal is to keep retrying in station mode and require a deliberate recovery action to enter setup mode. This avoids turning a transient outage into an open onboarding surface.

### Recovery entry

The product needs a deliberate, customer-understandable way to enter setup again without a working network. The current development board's BOOT button and GPIO must not be assumed to exist on the production PCB.

**Open hardware/product decision:** select a physical recovery input or another approved local recovery mechanism, including its debounce, hold duration, feedback and protection against accidental activation. Until that is selected, recovery entry is an interface requirement, not an implemented GPIO behavior.

## 3. Browser provisioning flow

Use ESP-IDF v6.1.1 native SoftAP, DHCP, DNS redirection and `esp_http_server`. The v6.1.1 captive-portal example demonstrates DNS redirection, HTTP redirection and DHCP Option 114 captive-portal advertisement. Use it as a reference for native component integration, not as a drop-in production security solution.

Recommended customer flow:

1. Device enters unprovisioned or deliberate recovery mode.
2. Device starts a uniquely named setup SSID, for example `MoonLamp-Setup-<short-device-id>`.
3. Customer joins the device's secured setup network. A QR code on the product/packaging may encode the SSID and per-device access secret.
4. The phone's captive-network assistant may open the portal. A printed local URL such as `http://192.168.4.1/` remains available if automatic pop-up does not occur.
5. The page asks only for the customer's Wi-Fi SSID and password, with a clear show/hide option and a short connection-progress result.
6. Device stores the candidate only in temporary RAM state, attempts station association, and waits for DHCP.
7. Only after successful IP acquisition does the device commit the candidate as the active credential set.
8. Device stops the setup AP, DHCP/DNS redirectors and portal, then continues in station mode.
9. If validation fails, the previous active credentials remain authoritative. For first-time setup, the setup portal remains available and explains the failure without echoing the password.

Do not attempt to redirect HTTPS traffic. Captive portal detection is best-effort across operating systems; the portal URL must be visible in the setup instructions.

## 4. Setup-network security

The old prototype's shared password `moonlamp-setup` is explicitly rejected for production.

Recommended direction:

- Use WPA2-Personal with a unique, high-entropy per-device setup passphrase; do not use a fleet-wide shared PSK.
- Deliver setup access information through a product-specific QR/label or another approved ownership-verification process. The SSID/device identifier is public metadata, not an authentication secret.
- Limit setup AP clients to the minimum needed for onboarding (initial proposal: one active client).
- Keep the portal limited to the credential submission and status endpoints. No engineering console, arbitrary command endpoint, filesystem browser or update endpoint.
- Apply strict input length limits, SSID/password validation, request timeouts and bounded HTTP connections.
- Never log, display back, persist in diagnostics, or include candidate passwords in error responses.
- Stop the AP and captive services after successful onboarding.
- Do not claim that WPA2 protects credentials end-to-end: the portal uses HTTP on the local setup network in the referenced ESP-IDF example. Decide whether a stronger authenticated transport is warranted after evaluating captive-assistant compatibility and certificate UX.
- Define how a replacement device, returned product, ownership transfer and lost setup secret are handled. Do not solve these cases by reusing a universal password.

**Security dependency:** per-device secrets need a manufacturing source and storage strategy. Secure Boot, Flash Encryption and NVS encryption are not enabled in the current prototype baseline. The production design must align secret provisioning, key protection, recovery and manufacturing before this feature is released.

## 5. Credential transaction and persistence boundary

The active credential set is the last network configuration known to work. A replacement is a candidate until proven.

Proposed transaction:

1. Validate request shape and bounds before changing Wi-Fi configuration.
2. Keep the candidate in RAM while testing it. Do not overwrite active NVS values.
3. Configure station mode with the candidate and wait for both association and DHCP success within a defined validation deadline.
4. If successful, write the candidate as the new active credential record using NVS commit semantics, verify the committed record, then retire the old record.
5. If the candidate fails, restore the old station configuration and credentials. If no old credentials exist, remain in setup mode.
6. On reboot during candidate validation, load the last committed active credentials. An uncommitted RAM candidate is discarded.
7. On reboot during NVS commit, the versioned record format must allow deterministic selection of a complete valid active record; never accept a partially written candidate.

Use ESP-IDF NVS. Keep Wi-Fi driver's persistent credential storage disabled if the application is the authoritative transactional owner; confirm the exact ESP-IDF v6.1.1 behavior and API configuration during implementation. Do not maintain two competing persistent copies of credentials.

The credential schema should be versioned and bounded. The implementation must handle empty SSIDs, maximum-length valid SSIDs/passwords, hidden SSIDs if supported by the product, open networks only if explicitly allowed, and invalid UTF-8/control input without memory-unsafe assumptions.

## 6. Runtime power and network policy

- Normal mode is station-only. Do not leave SoftAP, captive DNS or provisioning HTTP active.
- Do not select Wi-Fi modem sleep policy based only on a theoretical power saving. Measure idle/active current, latency and missed-control behavior on the actual board and enclosure.
- Start with ESP-IDF's documented default power policy. Evaluate modem power save as a separate measured change.
- Keep the radio configuration aligned with the classic ESP32's supported 2.4 GHz operation and applicable regulatory domain.
- Do not add cloud keepalives, periodic polling or background scans without a product requirement.
- A loss of internet access is not equivalent to loss of local Wi-Fi. The device's local services should remain available when the router/LAN is up even if the WAN is down.

## 7. Resource and service boundaries

- Use the default ESP-IDF event loop and ESP-IDF Wi-Fi/netif lifecycle.
- Event handlers perform bounded bookkeeping and enqueue/defer any slow work. Do not perform NVS commits, blocking network probes or portal rendering inside Wi-Fi event callbacks.
- Use the native DHCP server/client and lwIP services provided by ESP-IDF.
- Use one bounded HTTP server instance for the portal, with setup-only routes registered only while provisioning is active. Do not start a second custom TCP listener.
- Keep DNS captive redirection confined to setup mode and stop it cleanly before normal station operation.
- Reconcile service startup/shutdown idempotently to tolerate repeated disconnect/got-IP events.
- Expose diagnostics as counters and milestones: disconnect reason, reconnect attempt count, time to association, time to DHCP, setup failure category and current product network condition. Never include credentials.

## 8. Proposed acceptance criteria

These are engineering targets for a first qualification plan, not promises about all customer routers. Confirm them on the actual module, router mix and enclosure before freezing them.

| Area | Proposed testable target | Test conditions |
|---|---|---|
| First-boot portal | Portal page reachable within 30 s of power-on | Clean NVS, supported phone/laptop, controlled RF |
| Credential validation | Candidate accepted only after association and DHCP | Valid, wrong-password, missing-router and DHCP-failure cases |
| Failed replacement | Previous credentials survive every failed replacement test | Existing known-good network, repeated invalid candidates |
| Recovery | Deliberate recovery action starts setup portal within 10 s | Approved production recovery input; not assumed dev-board BOOT pin |
| Reconnect | Regain local IP within 60 s after a known test AP/router returns | Controlled router outage, no device reboot |
| Reconnect stability | No rapid retry loop; retry interval caps at 30 s | Router unavailable for at least 30 min |
| Service lifecycle | No setup AP/DNS/portal after successful onboarding | Verify radio mode and listening services |
| WAN independence | Local control remains reachable with WAN disconnected | Router/LAN remains operational |
| Runtime | No connectivity-triggered reboot during a 72 h network fault/recovery soak | Repeated AP loss, DHCP changes, WAN-only outages |
| Resource margin | At least 32 KiB free heap reserve at steady state, with minimum-free and largest-block telemetry | Wi-Fi connected, local service active, representative clients; review against measured component allocation |
| HTTP bounds | Reject oversized credential requests; handler completion under 2 s excluding network association | Boundary-size inputs, slow clients and disconnects |
| Secret handling | No password appears in logs, status payloads or error pages | Automated log/payload inspection |

The 32 KiB heap reserve is an initial engineering floor, not a substitute for measuring largest contiguous allocation and transient peaks. Raise it if the selected HTTP/TLS/security configuration needs more. Stack high-water requirements must be measured per task and reviewed separately.

## 9. Fault-injection test matrix

Automate what can be tested on host/CI and reserve radio/hardware cases for a controlled bench:

- no credentials / corrupt credentials / unknown schema version;
- valid credentials, wrong password, hidden SSID, unsupported network security;
- AP absent, AP appears late, weak signal, association rejected;
- DHCP absent, delayed DHCP, lease renewal, changed IP address;
- router reboot, channel change, WAN-only outage, DNS failure;
- power loss before candidate validation, during NVS commit and immediately after commit;
- repeated submit, browser refresh, concurrent client attempt and slow HTTP client;
- setup AP stop/start and repeated Wi-Fi event delivery;
- long-duration reconnect and memory/stack monitoring.

A host test cannot prove RF behavior, ESP-IDF driver behavior, current draw or captive assistant behavior. Those require hardware qualification.

## 10. Decisions required before implementation

1. **Recovery mechanism:** which physical input or approved customer action re-enters setup mode on the production PCB?
2. **Per-device setup secret:** how is it generated, printed/provisioned, protected at rest and recovered during ownership transfer?
3. **Setup transport:** is WPA2-protected local HTTP acceptable for the product threat model, or is a stronger authenticated transport required despite captive-assistant compatibility costs?
4. **Open Wi-Fi networks:** should customers be allowed to provision an unencrypted network?
5. **SSID discovery:** should the portal list nearby networks (extra scan time/complexity) or require manual SSID entry with an optional scan?
6. **Recovery policy:** confirm the recommendation that ordinary router outages do not automatically expose setup AP; setup is entered on first boot or deliberate recovery.
7. **Acceptance limits:** approve or revise the proposed timings, 32 KiB heap reserve and 72 h fault soak after baseline measurements.

## 11. Implementation sequence after decisions

1. Implement a small station-only connectivity slice using native ESP-IDF APIs and event handlers; no portal yet.
2. Add host-testable credential schema/validation and deterministic reconnect policy tests.
3. Add transactional credential replacement with power-cut/reboot test coverage.
4. Add secured SoftAP and minimal HTTP captive portal.
5. Add recovery input only after its board interface is confirmed.
6. Add discovery/service lifecycle only when the local control service is designed.
7. Measure memory, stack, current, temperature and long-duration behavior before adding more network features.

Do not implement dashboard, OTA, cloud services, LED control or a parallel networking abstraction as part of this subsystem.
