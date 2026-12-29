# Local control and device discovery design

**Status:** proposed design; implementation not started  
**Platform:** native ESP-IDF v6.1.1, classic ESP32 prototype  
**Scope:** local browser UI, authenticated control API, ownership and LAN discovery  
**Dependencies:** [Connectivity and browser provisioning design](CONNECTIVITY_PROVISIONING_DESIGN.md)

## 1. Product outcome

A customer on the same home network can discover the Moon Lamp, inspect basic status and control only approved product functions. The experience must not depend on a fixed DHCP address, cloud service or serial console. Public-internet remote access is out of scope. Local operation must continue when the WAN is down but the LAN remains available.

## 2. Native implementation

- Use ESP-IDF `esp_http_server` for one same-origin dashboard and API.
- Use Espressif's maintained `espressif/mdns` component to advertise `moonlamp-<short-device-id>.local` after station IP acquisition.
- Reconcile the HTTP service and discovery on IP acquisition, loss and address change. Do not leave stale mDNS records.
- Keep handlers bounded and short; defer slow persistence or product operations.
- Do not add a general-purpose web framework, custom TCP server, second network stack or cloud dependency.
- Evaluate ESP Local Control only if its transport/client model materially simplifies the API. Avoid overlapping control interfaces.

## 3. API contract

Use explicit resource semantics and a versioned schema:

| Operation | Method | Example | Policy |
|---|---|---|---|
| Read device summary | GET | `/api/v1/device` | Paired/local session |
| Read approved lamp state | GET | `/api/v1/lamp` | Paired/local session |
| Change approved lamp state | PUT/PATCH | `/api/v1/lamp` | Owner authorization |
| Read update status | GET | `/api/v1/update` | Paired/local session |
| Start update | POST | Not enabled initially | Separate update authorization |

No state-changing GET routes. No shell, GPIO, filesystem, NVS, credential readback, reboot or unrestricted debug endpoints. Do not invent brightness ranges, scenes, fades or other lamp semantics before the product feature set is approved. Bound every request and response; return stable error categories without secrets or internal storage details.

## 4. Authentication and ownership

Authentication is a release-blocking product/security decision.

Recommended direction:
- First access requires a per-device setup/ownership secret delivered through a product QR/label or an approved physical-presence pairing process.
- No universal password, shared fleet token or undocumented default credential.
- Pairing establishes owner authorization; secrets/verifiers are stored using the eventual production key-protection strategy.
- Reset, re-pairing and ownership transfer revoke all old sessions and credentials.
- Use short-lived, revocable sessions; enforce authorization on the device for every mutating request.
- Rate-limit pairing attempts. Never place secrets in URLs, referrers, logs, HTML, status responses or browser local storage.

### Transport threat model is unresolved

Plain HTTP on a home LAN does not protect against another compromised LAN client. A bearer token can be observed and replayed. WPA2 protects the radio link, not every client on the customer's LAN.

Options requiring an explicit decision:

1. **LAN-trust HTTP:** simplest, but explicitly accepts that other trusted-LAN clients may observe or alter traffic. This must not be described as end-to-end secure.
2. **Device-authenticated HTTPS:** requires a per-device certificate and a practical browser trust/onboarding, renewal and recovery strategy. Self-signed certificate warnings may be unacceptable.
3. **Authenticated messages:** per-device keys, nonces, replay protection and request authorization; message authentication alone does not provide confidentiality and must be designed carefully.

Do not silently choose HTTP merely because it is easiest. Do not claim security until the selected model is reviewed and tested.

## 5. Browser and server hardening

Regardless of transport:
- Same-origin dashboard/API; no permissive CORS.
- Strict content security policy; no third-party scripts, fonts, analytics or remote assets.
- If cookie sessions are used, set appropriate HttpOnly/SameSite/Secure attributes for the chosen transport and implement CSRF protection.
- Validate origin/host where supported, but never treat those checks as authentication.
- Bound body, header, URI and response sizes; reject unsupported content types and malformed JSON.
- Bound connections and idle/request timeouts. Slow clients must not exhaust heap or server slots.
- Make state changes idempotent where practical and reject invalid transitions.
- Never perform Wi-Fi scans, OTA downloads, NVS migrations or blocking product work inside request handlers.
- Escape untrusted text in HTML. A browser disconnect must not leave a product operation half-applied.

## 6. Discovery

### Primary: mDNS

Advertise a stable, non-secret hostname such as `moonlamp-a1b2c3.local`. Do not expose a full serial number or MAC address. Detect hostname conflicts and apply a deterministic suffix.

mDNS is best-effort: client OS, VPN, guest network and router behavior varies. It must not be the only customer instruction until tested across the target matrix.

### Fallback candidates

| Candidate | Benefit | Limitation |
|---|---|---|
| DHCP client hostname | May appear in router client list/DNS | Router-dependent; not a universal URL |
| Show current IP in setup success page | Simple | Address can change |
| Router DHCP reservation | Stable after customer action | Router-specific and burdensome |
| Companion app/local discovery | Potentially polished | Adds app development/support; not currently required |
| LAN broadcast discovery | Can find same-subnet devices | Browser cannot directly send arbitrary UDP; isolation varies |

Recommended baseline: mDNS primary, DHCP hostname as a hint, and show current IP/hostname during onboarding. Explain that the IP may change. Before production, test real routers/clients and decide whether this fallback is sufficient or a companion app is required. Never assume a fixed IP.

## 7. Status data

Keep status small and non-sensitive: product/firmware version, short public device ID, uptime/reset category, network condition and current local address, approved logical lamp state, and update status. Do not expose passwords, pairing secrets, raw keys, full internal logs or unrestricted diagnostics.

## 8. Proposed acceptance criteria

Initial engineering targets; validate against the actual module, client/router matrix and measured resource envelope.

| Area | Proposed target | Test |
|---|---|---|
| Status latency | p95 under 250 ms | Same LAN, controlled signal |
| Control latency | p95 under 500 ms | No flash erase/long work in handler |
| Service startup | UI usable within 5 s after DHCP success | Measure separately from station association |
| Request bounds | Reject body over 2 KiB initially | Boundary and malformed inputs |
| Concurrency | 5 simultaneous clients without reset or unbounded heap loss | Polling and slow clients |
| Slow clients | Release stalled connections within 10 s | Partial headers/body/disconnect |
| Authorization | All unauthenticated mutations rejected; GET never mutates | Automated method/route matrix |
| Revocation | Reset/re-pair invalidates old sessions | Reboot/reset/ownership tests |
| Discovery | mDNS resolves on approved matrix; address changes update records | Android/iOS/Windows/macOS/Linux and routers |
| WAN independence | Local control works with WAN disconnected | LAN remains operational |
| Soak | 72 h without reset, leak trend or handler starvation | Representative polling load |

Revise these targets if actual heap, Wi-Fi latency or product behavior requires it. Heap reserve and task-stack criteria are shared with the connectivity subsystem, not separate budgets.

## 9. Test matrix

Unauthenticated mutations; expired/replayed/revoked sessions; pairing rate limits; CSRF/cross-origin requests; malformed and oversized bodies; slow clients; concurrent requests; DHCP/address changes; mDNS conflict; WAN-only outage; reset and ownership transfer; heap/stack high-water, largest free block, latency and 72-hour soak.

Host tests can validate schemas, authorization and input bounds. Hardware/network tests are required for Wi-Fi, mDNS, browser compatibility, memory pressure and power/thermal behavior.

## 10. Decisions required before implementation

1. Approve dashboard features and exact lamp-control semantics.
2. Select the local threat model and transport (LAN-trust HTTP, device-authenticated HTTPS or authenticated messages).
3. Choose pairing and ownership-transfer/reset UX coordinated with per-device secret manufacturing.
4. Decide whether mDNS + DHCP hostname + onboarding IP is sufficient or a companion app is required.
5. Keep local update initiation disabled by default until OTA authorization/release policy is designed.
6. Approve or revise latency, body-size, concurrency and soak targets after measurement.

## 11. Implementation sequence

1. Define a versioned product-neutral API schema and host tests.
2. Select and test authentication/transport before exposing mutating routes.
3. Implement minimal same-origin dashboard/status using `esp_http_server`.
4. Add only approved lamp operations through the product model.
5. Add mDNS lifecycle and test fallback across clients/routers.
6. Add concurrency, slow-client, authorization and soak tests.

Do not add cloud control, public port forwarding, BLE, companion-app support, OTA initiation or unapproved lamp scenes as incidental scope.
