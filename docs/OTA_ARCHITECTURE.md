# Rust-native OTA and firmware architecture

**Active development branch:** `experimental`  
**Current state:** signed OTA manifest schema v2, direct GitHub Releases HTTPS transport, stage-specific flash errors, structured UART logger, and emulator-backed flash/rollback tests.  
**Not production-qualified:** TLS certificate verification, local-control authentication, radio power policy, hardware-backed anti-rollback, and physical-device OTA qualification remain open.

## 1. Hardware and flash layout

The current prototype target is a classic ESP32 with 4 MiB flash. Manufacturing may select a different MCU or board; profiles and runtime compatibility checks must gate that change.

The prototype partition map reserves:
- `factory`: 0x20000, size 0x120000
- `ota_0`: 0x140000, size 0x120000
- `ota_1`: 0x260000, size 0x120000
- `lunar_cfg`: 0x380000, size 0x10000
- `nvs`: 0x390000, size 0x10000
- ESP-IDF OTA metadata and PHY data use their standard low-flash partitions.

The application image must fit wholly in one 0x120000 OTA slot. The adapter rounds erase length to 4 KiB and enforces 16-byte write alignment and slot bounds. The active partition is discovered from the running image; the inactive target is selected by the ESP-IDF OTA updater. Factory boot with uninitialized OTA metadata is supported: the bootloader falls back to factory, and the updater selects OTA0. CI exercises that path using the actual ESP32 flash adapter.

## 2. Identity and signed manifest schema v2

The canonical signed manifest is exactly 216 bytes: a 152-byte body plus a 64-byte Ed25519 signature. Schema v2 uses magic `LUNARUP2`, format version 2 and signature domain `MOONLAMP-UPDATE-MANIFEST-V2\0`.

Product, board and flash-layout names remain human-readable in the canonical TOML profile and release metadata. The signed manifest stores three fixed-size 128-bit binary identifiers instead of truncated strings. Each identifier is:
- byte 0: identifier encoding version 1;
- bytes 1–15: the first 120 bits of SHA-256 over the domain `MOONLAMP-DEVICE-ID-V1\0`, the field name, a zero separator and the full profile value.

The profile parser validates names and rejects an identifier collision between product, board and layout. Build-time firmware generation and the release tool call the same derivation function.

The manifest also binds MCU family/variant, silicon and hardware revision ranges, flash capacity, bootloader ABI, channel, firmware/security versions, image length and image SHA-256. Parsing is strict; unsupported schema, invalid IDs, nonzero reserved bytes, incompatible hardware, bad signatures, version-floor violations, wrong lengths or digest mismatches fail closed.

This is a deliberate protocol break. Firmware already installed on prototype devices cannot parse schema v2 and needs one USB firmware update before it can use OTA. No legacy parser is retained.

## 3. OTA delivery and trust boundaries

The device requests public assets directly from GitHub Releases:
- development: `dev-latest/manifest.bin` and `dev-latest/firmware.bin`;
- stable: `stable-latest`, with stable publishing disabled.

The firmware uses TLS over TCP port 443 and permits only the configured GitHub origin plus explicitly allowlisted HTTPS release-asset redirect hosts. The current client is `SmallHttpTlsClient::unverified`: traffic is encrypted, but the server certificate and hostname are not verified. Ed25519 signature verification and the image digest—not TLS—are currently the firmware authenticity boundary. This is a development tradeoff and a production security blocker. Do not send credentials or customer secrets through OTA.

The legacy Cloudflare Worker code is not in the active device delivery path. Development signing uses a protected GitHub Actions secret and manual release workflow. Stable signing material must be separate and offline-controlled; stable publishing remains disabled.

## 4. Installation transaction and recovery

1. Wait for the existing Wi-Fi station connection and DHCP configuration.
2. Fetch and strictly parse the fixed-size signed manifest.
3. Verify signing-key identity, Ed25519 signature, product/board/layout IDs, MCU and silicon compatibility, hardware revision, flash capacity, bootloader ABI, channel and version/security floor.
4. Select the inactive OTA slot and reject an image that cannot fit before erasing.
5. Validate response framing and exact content length before starting flash writes.
6. Stream bounded image fragments to the inactive slot; do not allocate an image-sized buffer.
7. Verify received length and digest, read the image back from flash, and validate the ESP image descriptor/chip/revision.
8. Persist the pending candidate journal before changing boot selection.
9. Activate the inactive slot while ESP-IDF rollback remains armed.
10. Wait for BOOT/GPIO0 to be released, allow the success log to drain, then software-reset into the candidate slot.
11. Confirm the image only after mandatory startup health milestones pass, then commit the confirmed software version floor.

Failures before activation leave the active slot selected. Partial writes can affect only the inactive slot. The adapter now propagates stage-specific errors for partition discovery, updater setup, target selection, erase, write, read, pending-state persistence and boot activation. The structured logger reports the stage and transaction context.

The OTA version journal is stored in reserved sectors of `lunar_cfg`, separate from ordinary settings. It records the pending slot, version/security floor and image digest and reconciles interrupted confirmation after reboot. This protects against network replay and accidental downgrade, not a full flash rewrite. Production needs a qualified hardware-backed monotonic mechanism. Physical eFuse programming remains prohibited by policy.

The previous physical-device `FlashFailure` has not yet been proven resolved. The new firmware will identify the failing flash stage; a hardware test is still required to establish the physical root cause.

## 5. Serial diagnostics

Firmware serial output is routed through the allocation-free logger in `src/platform/logging.rs`, except for a minimal direct-UART panic fallback. Each record includes boot-relative milliseconds, severity, module and a deterministic 32-bit FNV-1a event ID derived from its static format string. The logger formats with `core::fmt::Arguments` and allocates no heap.

The default build enables ERROR/WARN/INFO. Cargo features `log-debug` and `log-trace` enable more verbose output; the no-feature CI emulator build retains INFO so its boot sentinels remain observable. The current firmware sources contain no scattered `println!` calls outside the logger backend and panic fallback.

## 6. Network and power policy

The current firmware keeps the Wi-Fi station connected for local control and OTA. The pinned `esp-radio 1.0.0-rc.0` default power-save mode is `PowerSaveMode::None`, so the modem radio remains on. Modem sleep options are exposed through an unstable API and trade power consumption for receive latency and throughput. Do not select a mode without measuring board current, temperature, local-control responsiveness and OTA reliability on the actual hardware.

OTA is implemented but not scheduled. Any future scheduler must run after startup health, use a conservative interval/backoff and never interrupt provisioning or active user control.

## 7. Local control security

The TCP port 80 control server is currently unauthenticated, and state-changing routes use GET. Any device on the same Wi-Fi network can change lamp power, brightness or scene. Do not port-forward or expose this API to the public internet. Before commercial deployment, define per-device credential provisioning/rotation, authenticated state-changing requests, and strict request/rate limits. This is a production blocker.

## 8. CI coverage and remaining qualification

CI currently passes:
- portable manifest, OTA transaction and release-tool tests;
- classic ESP32 release build and rollback-enabled bootloader build;
- factory-boot emulator test using the actual flash adapter;
- settings-map flash emulator test;
- OTA rollback, confirmation and version-floor emulator tests;
- ESP32-S3 portability build/emulator.

CI cannot prove RF performance, power/thermal behavior, TLS server identity, real GitHub transfer behavior, flash electrical behavior or physical board identity. Those require separate qualification.

Production blockers:
- verified TLS certificate/hostname validation with a trusted time strategy;
- authenticated local control API and safe HTTP method semantics;
- measured always-on Wi-Fi power/thermal profile and a qualified power-save choice;
- hardware-backed anti-rollback and a real hardware revision source;
- full transport/flash/power-loss fault injection and physical-device OTA qualification.

No device was flashed and no production release was published as part of this work.


## Runtime OTA-data reconciliation

The application that is actually executing is authoritative when selecting an inactive update slot. The ESP-IDF bootloader can tolerate one valid OTA-data sector when its peer is torn, while the pinned `esp-bootloader-esp-idf 0.7.0` Rust reader rejects the pair if either entry is invalid. Before an update, the platform adapter therefore reconciles invalid or stale OTA selection metadata to the running factory/OTA partition, verifies that reconciliation, and only then selects the opposite OTA slot. This also handles bootloader rollback where the newest OTA sequence names an aborted image but an older image is running.

When activating a fully written and validated candidate, the adapter selects the exact target partition and explicitly records `OtaImageState::New`; this is required for the rollback-enabled bootloader to place the candidate into pending verification. Emulator qualification covers erased/corrupt records, one-valid/one-torn records while either OTA slot is running, and valid-but-aborted newer selections that cause bootloader fallback.
