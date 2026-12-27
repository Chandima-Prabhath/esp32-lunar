# Production readiness checklist

Project-wide rules and approval boundaries are defined in
[POLICIES.md](../POLICIES.md). This checklist tracks implementation status and
does not override those policies.

Rust is the sole firmware implementation, but the current branch remains an
engineering prototype and is not a client production release.

## OTA authenticity, transport and recovery

- [x] Canonical single-image OTA manifest with Ed25519 signature, key ID,
  device compatibility fields, firmware/security versions and SHA-256 digest.
- [x] Rust-native release package tool that validates ESP images and signs the
  canonical manifest.
- [x] Fixed-origin TLS 1.3 transport with certificate verification deliberately
  disabled; no CA store or trusted wall clock is required.
- [x] Strict response validation: no redirects, duplicate framing, transfer or
  content encoding, incorrect content lengths or unexpected content types.
- [x] Signed-manifest preflight before image request and before inactive-slot
  erase.
- [x] Fixed-buffer streaming into the inactive OTA slot, digest verification,
  flash readback and ESP image validation before activation.
- [x] Rollback-enabled ESP-IDF bootloader build and emulator tests for failed
  candidate rollback and healthy candidate confirmation.
- [x] Implement a CRC-checked two-slot firmware/security version journal. The
  pending candidate is written before boot selection; the confirmed floor is
  committed only after bootloader confirmation and startup health milestones.
- [ ] Qualify a hardware-backed anti-rollback mechanism for production. The
  flash journal is not resistant to a full flash rewrite.
- [ ] Enable OTA scheduling only after runtime identity checks and live
  end-to-end transport/recovery tests are complete.
- [ ] Add runtime MCU family/variant/revision and flash-capacity discovery;
  compile-time board constants alone are not sufficient for production.
- [ ] Deploy the Cloudflare Worker and run live TLS/HTTP interoperability tests
  against actual GitHub Release assets.
- [ ] Configure the development-only signing secret and test a manually
  dispatched development OTA release.
- [ ] Implement production trust-anchor/keyring separation and offline
  production key custody. Stable release generation is disabled.
- [ ] Exercise interrupted download, power loss during erase/write, failed
  readback, bad signature, incompatible device, rollback and first-boot health
  confirmation on physical hardware after explicit approval.

## eFuse and hardware security

- [x] Add a fail-closed eFuse provisioning policy: physical burns disabled by
  default, separate opt-in feature, explicit acknowledgement gate and no CI
  opt-in.
- [x] Add a software-only monotonic eFuse secure-version model and run it in
  CI; this validates policy logic, not silicon/bootloader enforcement.
- [ ] Define Secure Boot v2, flash encryption, eFuse provisioning, recovery and
  production key custody for manufacturing.
- [ ] Define an eFuse security-version budget and approved production
  provisioning procedure. Never burn irreversible fields during ordinary
  development or CI.

## Device and manufacturing security

- [ ] Protect Wi-Fi credentials at rest and define reset/erasure behavior. The
  prototype does not yet have a production credential-protection model.
- [ ] Implement customer Wi-Fi onboarding and safe credential replacement.
- [ ] Authenticate and authorize local control API access.
- [ ] Implement the physical LED driver after the strip, driver IC, current
  limits, thermal limits and electrical interface are finalized.
- [ ] Validate continuous 24/7 operation, thermal behavior, Wi-Fi reconnects,
  brownouts and repeated power interruptions.
- [ ] Define manufacturing provisioning, board identity, factory tests and
  safe recovery for every approved hardware profile.

## Hardware qualification

- [ ] Confirm the production module/MCU variant, silicon revision, flash
  capacity, crystal, GPIO mapping and partition map.
- [ ] Approve each physical board profile with manufacturing evidence.
  ESP32-S3 remains compile/emulator portability only.
- [ ] Validate factory flashing, bootloader recovery, OTA slot sizing and
  rollback behavior on each approved board.
- [ ] Measure peak RAM/stack use for TLS, OTA buffers and concurrent local
  control under realistic conditions.

CI builds and emulates firmware. It does not validate physical hardware, flash
devices, deploy OTA, or approve a client production release. Do not enable OTA
in production builds until the security and recovery gates above are complete.

Physical eFuse programming remains unavailable by default. The checked-in
`firmware/rust/security/efuse-policy.toml` keeps it disabled. The emulator
model is software-only and cannot burn or persist physical eFuse state.
