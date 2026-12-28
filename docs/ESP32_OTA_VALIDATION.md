# ESP32 OTA validation strategy

## Automated gates

The firmware workflow validates OTA in complementary layers:

1. **Portable transaction tests** exercise signed-manifest policy, image digest
   verification, malformed input, flash fault injection, and recovery without
   hardware.
2. **Nanofish HTTPS host integration test** uses the exact production
   `HttpTlsClient` type, enables RSA TLS server signatures (with the device
   allocator), and uses its 2048-byte request / 4096-byte TLS-read /
   2048-byte TLS-write buffers. It performs a TLS 1.3 handshake, receives a
   GitHub-style HTTPS 302 redirect, parses the signed-asset endpoint, then
   streams a large firmware body in deliberately fragmented writes through
   Nanofish's `BodySink` API. The test also enforces a bounded request-future
   size. This isolates the TLS/HTTP transport from radio-driver limitations.
3. **ESP32 emulator tests** boot the real ESP32 image and exercise CPU startup,
   flash adapters, OTA-data recovery, persistent settings, and rollback state.

## Wi-Fi emulator limitation

esp-emu 1.6.0 starts its virtual Wi-Fi access point and user-mode NAT, but the
current Rust `esp-radio` adapter stalls synchronously inside
`WifiController::new()` on the classic ESP32 emulator. The firmware never
reaches station association or DHCP. The workflow therefore does **not** claim
that the emulator qualifies this Rust Wi-Fi driver, and it does not treat a
virtual AP existing as proof that the station path works.

This limitation is recorded as an explicit hardware-in-the-loop requirement,
not bypassed with a fake "Wi-Fi connected" result. The host integration test
qualifies Nanofish TLS and HTTP streaming independently; it does not qualify
the physical radio, MAC interrupts, RF timing, or DHCP association.

## Hardware qualification gate

Before any client/production release, qualify the exact image on each
supported physical board profile: radio initialization, association and DHCP,
the BOOT-triggered OTA path, GitHub TLS and redirect handling, full streamed
download, signature/hash/image validation, slot activation, candidate
confirmation, and rollback after a deliberately unconfirmed candidate.
Record heap headroom and stack integrity before and during OTA.

## Security status

The current prototype's Nanofish TLS client is constructed with
`HttpTlsClient::unverified`. The signed Ed25519 manifest and image digest
authenticate firmware content, but they do not authenticate the HTTPS server.
Verified TLS with a managed trust anchor and a defensible time strategy remains
a production blocker. The host integration test intentionally mirrors the
current unverified-client policy and does not change that security status.
