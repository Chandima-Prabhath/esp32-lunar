# ESP32 OTA validation

## Automated validation layers

1. **Portable transaction tests** cover signed-manifest policy, compatibility preflight, image digest verification, malformed input, flash fault injection and recovery without hardware.
2. **Nanofish host integration tests** exercise the production HTTP/TLS client type against a local TLS fixture, including TLS 1.3, a GitHub-style HTTPS redirect, release-asset endpoint parsing and streamed firmware data. These tests isolate the HTTP/TLS client from ESP32 radio behavior.
3. **ESP32 emulator tests** boot the real ESP32 image and exercise startup, flash adapters, persistent settings, OTA-data recovery, rollback, confirmation and version-floor state.
4. **CI build checks** compile the classic ESP32 target and the ESP32-S3 portability target.

## Emulator limitation

The current Rust `esp-radio` adapter stalls synchronously inside `WifiController::new()` on the classic ESP32 emulator. The emulator does not reach station association or DHCP. It therefore does not qualify the physical Wi-Fi path.

## Physical evidence — 2026-12-28

The user flashed the latest validated development package over USB. The board booted, passed runtime hardware identity checks, loaded saved Wi-Fi configuration, connected to the access point and obtained DHCP configuration (`192.168.1.32/24`).

A manually triggered development OTA request then failed while making the GitHub release HTTPS request:

```
GitHub release HTTP/TLS request failed: TcpError(Other)
OTA check/install failed: HttpTransport
```

The previous `InstrProhibited` panic was not reproduced in this test. This is useful progress, but OTA did not complete. The error is currently attributed only to the HTTP/TLS stream-I/O boundary; it does not prove Nanofish itself is defective or identify whether the cause is Nanofish, embedded-tls, Embassy TCP, esp-radio or their interaction.

## Qualification still required

A controlled physical test must eventually cover the full path: radio initialization, association, DHCP, DNS, GitHub request, redirect, manifest download and signature check, firmware streaming, digest/readback/image validation, slot activation, candidate confirmation and rollback after an unconfirmed candidate. Record heap headroom and stack integrity during the test.

Host and emulator success must never be presented as proof of physical OTA success. No physical flash or deployment is performed by CI.
