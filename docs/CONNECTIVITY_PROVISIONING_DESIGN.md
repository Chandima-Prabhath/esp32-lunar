# Connectivity and browser provisioning design

**Status:** station-only runtime slice implemented; customer provisioning and recovery remain design-only  
**Platform:** native ESP-IDF v6.1.1, classic ESP32 prototype  
**Scope:** station connectivity, customer setup AP/captive portal, recovery, and lifecycle integration

## Implemented station-only slice

The initial implementation lives in `firmware/esp-idf/components/connectivity`.

- Uses ESP-IDF's default event loop, default station netif and native Wi-Fi driver.
- Sets `WIFI_STORAGE_RAM`; the application-owned `nvs_product` credential record remains the sole persistent credential copy.
- Starts only when a valid saved credential record exists. No saved credentials means Wi-Fi remains stopped; there is no implicit setup AP.
- Exposes a read-only connectivity snapshot: `STOPPED`, `CONNECTING`, `ONLINE` or `RECONNECTING`.
- `ONLINE` means the station acquired IPv4 through DHCP; it does not claim Internet/WAN reachability.
- `WIFI_EVENT_STA_DISCONNECTED` changes state to `RECONNECTING`; `IP_EVENT_STA_GOT_IP` changes it to `ONLINE`.
- Disconnects trigger a separate small reconnect task. Retry delay starts at one second, doubles after each failed attempt and caps at 30 seconds. A successful IP event resets the delay.
- Event callbacks only update small state and notify the reconnect task; they do not perform NVS writes or blocking network work.
- No local server, mDNS, DNS redirector, captive portal or customer recovery GPIO is started.

The station component copies credentials into the driver configuration and clears its temporary configuration buffer. The application clears its loaded credential structure after startup returns. The Wi-Fi driver's credential persistence remains RAM-only.

The status snapshot is protected by a short SMP-safe critical section, so readers in application tasks cannot race state transitions. The reconnect task uses the same synchronized state instead of maintaining a second copy. A stopped status means this component has not started station networking; the product layer separately knows whether credentials were absent or storage failed.

This is a first runtime slice, not yet hardware-qualified. Validate association, DHCP, disconnect/reconnect, changed DHCP address, router/WAN independence, heap/stack, current and temperature on the actual board before adding services.

## Design objectives

1. A customer can configure Wi-Fi using an ordinary phone or computer browser. No serial console, development tool, or companion app is required.
2. Normal operation uses the customer's 2.4 GHz Wi-Fi network in station mode.
3. A router outage is a connectivity fault, not a product boot fault. The lamp must remain operational and must not reboot because Wi-Fi is unavailable.
4. Setup services exist only while onboarding or deliberate recovery is in progress.
5. A failed replacement network must never destroy the last known working credentials.
6. Reconnection is bounded, observable and does not create a rapid retry storm.
7. Network services only advertise the device as reachable after a usable IP configuration exists.
8. The design uses ESP-IDF's Wi-Fi driver, default event loop, esp-netif and lwIP. No parallel TCP/IP stack or custom network manager.

## Recommended full lifecycle

The following conditions remain product-level design requirements, not a second framework state machine.

| Product condition | Entry condition | Required behavior |
|---|---|---|
| Unprovisioned | No valid active Wi-Fi credentials | Start secured setup AP, DHCP, captive DNS and minimal HTTP portal |
| Connecting | Active credentials exist and station startup begins | Station mode; bounded association/DHCP attempt; lamp remains usable |
| Online | Station has acquired a valid IP configuration | Start/reconcile local control services and discovery; stop setup services |
| Reconnecting | Station disconnect or IP loss | Withdraw network availability; ESP-IDF reconnects under bounded backoff; keep lamp running |
| Setup/recovery | Explicit customer recovery action, or first-time provisioning | Start setup AP and portal; do not erase active credentials |
| Candidate validation | Customer submits replacement credentials | Keep candidate separate; associate and obtain DHCP before committing |
| Candidate rejected | Candidate association/DHCP fails or times out | Discard candidate; restore previous active credentials; remain recoverable |

## Normal station behavior

- Start station mode only when valid active credentials are present.
- Treat `WIFI_EVENT_STA_CONNECTED` as link association only. Do not mark the product online or start address-dependent services yet.
- Treat `IP_EVENT_STA_GOT_IP` as the point at which IPv4 network services may start or be reconciled.
- Treat station disconnect and IP-loss events as invalidating network reachability.
- Reconcile HTTP server and mDNS idempotently after IP acquisition; a DHCP address change must not leave stale discovery records.
- A router outage must not restart the product or lamp-output subsystem.
- Avoid two independent reconnect loops. The current component owns a single bounded retry task; driver events report attempt outcomes.
- Do not automatically expose a setup AP just because a customer's router is temporarily unavailable. Require a deliberate recovery action after initial setup.

## Recovery entry

The production board's recovery input has not been selected. Do not assume the development board's BOOT button or GPIO exists on the product PCB. Until the input is chosen, recovery is an interface requirement, not implemented GPIO behavior.

## Browser provisioning flow

Use ESP-IDF v6.1.1 native SoftAP, DHCP, DNS redirection and `esp_http_server`. Keep the customer flow limited to Wi-Fi SSID/password and connection progress. Never attempt to redirect HTTPS traffic; show a local URL as a fallback when captive assistant pop-up does not occur.

## Setup-network security

- Use WPA2-Personal with a unique, high-entropy per-device setup passphrase; reject fleet-wide shared PSKs.
- Limit setup AP clients and portal routes.
- Never log candidate passwords.
- Stop the AP and captive services after successful onboarding.
- Define per-device secret manufacturing, ownership transfer and recovery before release.
- Plain HTTP on the setup LAN has a distinct threat model and must be reviewed before production.

## Credential transaction

1. Keep candidate credentials in RAM while association and DHCP validation run.
2. Persist only after successful validation.
3. Commit and read back/validate the single versioned NVS record.
4. Retain the previous active record on candidate failure.
5. On reboot during candidate validation, load the last committed credentials.

## Runtime power and network policy

- Normal mode is station-only. Do not leave SoftAP, captive DNS or provisioning HTTP active.
- Keep the default ESP-IDF power policy until idle/active current and missed-control behavior are measured on the actual board and enclosure.
- Do not add cloud keepalives, periodic polling or background scans without a product requirement.
- A WAN outage is not equivalent to a LAN outage; local control should remain usable when the router/LAN remains operational.

## Acceptance criteria

| Area | Proposed target | Test |
|---|---|---|
| Reconnect | Regain local IP within 60 s after a known router returns | Controlled router outage, no device reboot |
| Retry stability | Retry interval caps at 30 s | Router unavailable for at least 30 min |
| WAN independence | Local control remains reachable with WAN disconnected | Router/LAN remains operational |
| Runtime | No connectivity-triggered reboot during 72 h fault/recovery soak | Repeated AP loss and WAN-only outages |
| Resource margin | At least 32 KiB free heap reserve at steady state, with largest-block and minimum-free telemetry | Wi-Fi active and representative services |
| Secret handling | No password appears in logs/status/errors | Automated log and payload inspection |

Hardware qualification is required for RF, DHCP, power, thermal and long-duration behavior. Host/CI builds cannot prove those properties.

## Decisions required before provisioning

1. Select the production recovery input or approved local recovery mechanism.
2. Define per-device setup-secret generation, provisioning, protection and recovery.
3. Approve setup transport threat model and open-network policy.
4. Decide whether SSID discovery is required or manual SSID entry is sufficient.
5. Approve numerical reconnect, heap, current, thermal and soak-test acceptance limits after measurement.
