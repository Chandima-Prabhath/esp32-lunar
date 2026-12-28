# ESP32 OTA validation strategy

## Automated gates

The firmware workflow validates OTA in layers:

1. **Portable transaction tests** exercise signed-manifest policy, image digest
   verification, malformed input, and flash fault injection without hardware.
2. **ESP32 emulator tests** boot the real ESP32 image and exercise the flash
   adapter, OTA-data recovery, persistent settings, and rollback state.
3. **End-to-end network OTA emulator test** starts the real ESP32 Wi-Fi station
   against esp-emu's built-in access point and user-mode NAT. It runs the same
   `check_and_install` function used by the physical BOOT-button task and
   downloads the currently published `dev-latest` signed image from GitHub.
   The pass marker is emitted only after DNS, TCP, TLS, GitHub redirect handling,
   signed-manifest verification, streamed image transfer, flash writes, image
   validation, and OTA activation have all succeeded.

The network test is intentionally an integration test against the public
development release endpoint. A missing, invalid, incompatible, or unreachable
development release fails CI; it is not silently replaced with a mocked success.

## What emulation does not prove

esp-emu models the ESP32 CPU and supported peripherals, including the Wi-Fi
station path and network transport. It does not reproduce the exact physical
board's RF environment, antenna, power integrity, thermal behaviour, silicon
errata under every interrupt load, or every real radio/MAC timing condition.
The emulator gate is therefore substantially stronger than a boot-only test,
but it is not a substitute for a final hardware qualification run.

Before any client/production release, qualify the exact image on each supported
physical board profile: association and DHCP, the BOOT-triggered OTA path,
GitHub TLS and redirect handling, full streamed download, signature/hash/image
validation, slot activation, candidate confirmation, and rollback after a
deliberately unconfirmed candidate. Record heap headroom and stack integrity
before and during OTA.

## Security status

The current prototype's Nanofish TLS client is constructed with
`HttpTlsClient::unverified`. The signed Ed25519 manifest and image digest
authenticate firmware content, but they do not authenticate the HTTPS server.
Verified TLS with a managed trust anchor and a defensible time strategy remains
a production blocker. The emulator test does not change that security status.
