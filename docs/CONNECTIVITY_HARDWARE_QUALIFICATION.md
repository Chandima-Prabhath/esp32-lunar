# Connectivity hardware qualification plan

**Status:** planned; not executed  
**Firmware branch:** `esp-idf/rebuild`  
**Target:** classic ESP32 prototype, ESP32-D0WD-V3 revision 3.1, 4 MiB flash  
**Framework:** ESP-IDF v6.1.1

## Purpose and limits

This plan defines how to qualify the station-only connectivity slice on the actual prototype. CI currently proves host credential-codec tests, native compilation and partition/image budgets. It does not prove RF association, DHCP behavior, reconnect timing, power, temperature or long-duration stability.

No hardware test has been run as part of this work. Do not flash or erase the user's board without explicit authorization. The board must remain recoverable.

## Non-negotiable safety constraints

- Do not burn, change, or inspect-write eFuses. In particular, do not enable Secure Boot, Flash Encryption, anti-rollback, download-mode restrictions or NVS encryption.
- Do not change bootloader security configuration or run any provisioning command that programs eFuses.
- Do not erase the full flash. Preserve the bootloader, partition table, OTA metadata and any user data unless a separately approved recovery plan says otherwise.
- Do not deploy OTA or test production-signed images.
- Do not place Wi-Fi passwords, setup secrets or device identifiers in Git, CI logs, screenshots or serial logs.
- Use only a development firmware build and a test network whose credentials the operator is authorized to use.
- Stop if the board identity, flash size or partition map differs from the expected prototype profile.

## Preconditions before the first test

1. Obtain explicit authorization to flash the development firmware to the prototype.
2. Confirm the board is the intended classic ESP32 and independently verify its 4 MiB flash profile using non-destructive identification.
3. Capture the current bootloader, partition table, OTA data and application recovery method before changing firmware.
4. Confirm USB serial recovery works and keep a known-good recovery image and instructions available.
5. Establish a credential-seeding method that does not commit secrets to the repository or embed them in a distributable binary. The current firmware has no customer provisioning UI, so do not assume credentials can be entered through a portal.
6. Use a stable, isolated 2.4 GHz test access point. Record its channel, security mode, DHCP lease duration and router configuration.
7. Measure baseline board input voltage/current and ambient temperature before Wi-Fi tests. Use a current-limited, correctly rated supply and safe measurement equipment.

## Test instrumentation

Capture, with timestamps:

- serial logs and reset reason;
- firmware commit, ESP-IDF version, chip revision and detected flash size;
- connectivity snapshot transitions;
- Wi-Fi disconnect reason codes and DHCP/IP acquisition events;
- free heap, minimum free heap, largest free block and reconnect-task stack high-water mark;
- supply voltage, average/peak current and board temperature;
- access-point/router event logs and assigned DHCP addresses.

Never log SSID passwords or dump the credential NVS blob.

## Test sequence

| ID | Scenario | Procedure | Expected result |
|---|---|---|---|
| C-01 | No saved credentials | Boot with product credential key absent | Connectivity remains stopped; no AP is started; lamp/product boot continues |
| C-02 | Valid credentials | Boot with valid test credentials and AP available | State progresses from connecting to online only after IPv4 acquisition |
| C-03 | Wrong password | Use a deliberately invalid test credential on a disposable test configuration | Reconnecting state; bounded retry; no reboot or credential disclosure |
| C-04 | AP unavailable at boot | Keep AP off through boot, then enable it | Device remains running and reconnects without a reboot |
| C-05 | AP interruption | Disable AP after online, wait, then restore it | State leaves online, retries with backoff and returns online after DHCP |
| C-06 | WAN-only outage | Keep router/LAN/AP operational while disconnecting WAN | Station remains online; local IPv4 connectivity is unaffected |
| C-07 | DHCP address change | Change the DHCP lease/address in a controlled test and force a fresh lease | Current state reflects IP availability; new address is logged; no stale address is assumed by future services |
| C-08 | Extended outage | Keep AP unavailable for at least 30 minutes | Retry interval never exceeds 30 seconds; no retry storm or reset |
| C-09 | Repeated recovery | Repeat AP interruption/recovery cycles | No progressive heap loss, task growth or connectivity-triggered reboot |
| C-10 | Extended soak | Run representative station-only workload for 72 hours with planned router faults | No connectivity-triggered reboot; resource/current/temperature remain within approved limits |
| C-11 | DHCP offers absent | Keep the AP available and allow association, but suppress DHCP offers; restore DHCP later | Each association/IP attempt is bounded to 30 seconds; the station is deliberately disconnected and retried with backoff; it eventually acquires IPv4 without a reboot |
| C-12 | IPv4 lease lost while associated | Allow the station to associate and obtain a lease, then force the DHCP lease to expire or remove the address without disabling the AP | The delayed lost-IP event moves status out of online; the connectivity task waits for the bounded attempt timeout, verifies the live netif, then owns disconnect/reconnect and backoff; IPv4 is restored without reboot |

## Reconnect behavior under qualification

A successful `esp_wifi_connect()` return means the request was accepted; it does not mean association or DHCP has completed. The firmware therefore bounds each association-plus-IPv4 attempt to 30 seconds. At timeout, the reconnect task checks the station netif for an already-installed IPv4 address before requesting a disconnect, then schedules recovery through the same bounded backoff path.

`IP_EVENT_STA_LOST_IP` is treated as a delayed indication that the netif may have lost its address, not as an instruction to reconnect directly from the event callback. The callback first checks the live netif and ignores a delayed stale notification if IPv4 has already been reacquired; otherwise it updates status and notifies the connectivity task. The task does not immediately disconnect on this notification: it returns to the bounded association/IPv4 wait, allowing a concurrent `GOT_IP` event to win. If the address is still absent at timeout, the task checks the live netif before requesting a disconnect and entering the normal backoff path. The IP event handler is registered for the full IP event base so both `GOT_IP` and `LOST_IP` are delivered. This path must still be verified against the pinned ESP-IDF build and real AP/DHCP behavior.

## Proposed acceptance targets

These are provisional engineering targets, not measured guarantees:

- Reacquire local IPv4 within 60 seconds after the known AP and DHCP service return.
- Retry delay is bounded at 30 seconds.
- No device reboot during router outages or WAN-only outages.
- At least 32 KiB free heap reserve at steady state, plus a healthy largest-free-block margin.
- No monotonic heap decline across repeated reconnect cycles.
- No credential material in logs or status responses.
- Current and temperature remain within limits defined by the actual board, enclosure, power supply and final LED load.

Record actual distributions and worst cases; do not report only averages. Revise thresholds based on measurement before product release.

## Exit criteria

The station-only slice is hardware-qualified only when all applicable tests pass, logs and measurements are reviewed, recovery has been demonstrated, and the test report records the exact firmware commit and board revision.

A successful CI build is not a substitute for these tests. Provisioning, local control, mDNS and OTA should remain out of scope until station behavior is qualified and the outstanding per-device setup-security/recovery decisions are approved.
