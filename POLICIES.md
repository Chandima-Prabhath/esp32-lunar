# ESP32 Lunar Engineering and Security Policies

These policies apply to the Moon Lamp firmware, OTA infrastructure,
manufacturing workflow and client devices.

## 1. Product principles

- Rust is the sole active device-firmware and OTA release implementation.
- Prefer coherent architectural corrections over compatibility shims and
  one-off patches.
- Client firmware must fail closed on invalid metadata, image integrity,
  hardware compatibility or flash geometry.
- Development builds must never become production releases by accident.

## 2. Irreversible hardware operations

- Physical eFuse programming is disabled by default and must remain disabled.
- Emulator-only eFuse models may be used for tests.
- No physical eFuse burn, secure-boot key programming, flash encryption
  provisioning or irreversible lifecycle transition may occur without a
  separate explicit owner approval for that exact operation.
- A config flag or CI green check is never authorization for an irreversible
  operation.
- Never flash a physical board or deploy firmware unless explicitly asked.

## 3. Branch and integration policy

- `experimental`: active engineering branch; independent development commits
  are made here.
- `dev`: integration branch; coherent, tested work is merged here. Do not use
  it for independent feature development.
- `main`: production-only branch. Promotion requires explicit owner approval,
  production qualification and a reviewed release.
- Do not force-update `main` as part of ordinary engineering.
- Do not delete recovery or artifact branches while workflows still depend on
  them.

## 4. OTA protocol and transport

- The canonical protocol is the Rust-native signed single-image OTA manifest,
  schema v2. `manifest.bin` is exactly 216 bytes: a 152-byte manifest body
  followed by a 64-byte Ed25519 signature. `firmware.bin` is one raw ESP
  application image; the device chooses its own inactive slot.
- The signed manifest binds product, board, layout, MCU family/variant,
  hardware and silicon revision ranges, flash capacity, bootloader ABI,
  channel, firmware/security versions, image size and SHA-256 digest.
- Ed25519 signature verification and the signed image digest are the firmware
  authenticity boundary. The release service is not trusted to authorize
  firmware.
- The device downloads assets directly from GitHub Releases. It permits the
  expected release redirect only when the destination is HTTPS on port 443 and
  uses an explicitly allowlisted GitHub release-asset hostname. The legacy
  Cloudflare Worker in `relay/` is not in the current device OTA path.
- Device transport uses TLS 1.3 but deliberately does not validate the server
  certificate, certificate chain, hostname or validity period. SNI is sent for
  routing only. This is an explicit project decision, not authenticated HTTPS.
  Do not introduce certificate verification as an implementation requirement
  or production gate.
- TLS is opportunistic encryption only. Active network intermediaries can
  impersonate the server, deny service or replay old signed releases. They
  cannot create a valid firmware signature. Therefore never send credentials,
  tokens, customer data or other secrets over OTA transport.
- The client rejects unexpected redirects, duplicate/incorrect content
  lengths, transfer/content encoding, unexpected content types and wrong
  object sizes.
- The device must verify the signed manifest and device compatibility before
  requesting the image. It must validate response headers before erasing the
  inactive slot, stream through fixed buffers, verify the image digest,
  read-back bytes, validate the ESP image and only then activate.
- A CRC-checked two-slot firmware/security-version journal is implemented.
  Pending state is persisted before boot selection; the confirmed floor is
  committed only after bootloader confirmation and startup health.
- The journal is not resistant to a full flash rewrite. Production requires a
  qualified hardware-backed monotonic anti-rollback mechanism.
- Automatic OTA scheduling remains disabled until runtime identity and live
  end-to-end recovery tests are complete.
- Bootloader rollback remains armed until startup health milestones pass.

## 5. Signing-key custody

- Private signing seeds never belong in the repository, source code, firmware,
  logs, workflow inputs or command-line arguments.
- The current embedded release trust anchor is development-only.
- A manually dispatched development OTA workflow may use the matching
  development signing seed through the repository Actions secret
  `LUNAR_OTA_DEVELOPMENT_SIGNING_KEY_HEX`.
- Production signing material must be separate, offline-controlled and must
  never be exposed to ordinary CI.
- Stable release publishing is disabled until a production trust anchor/keyring,
  production board profile and production key-custody process are implemented.
- Key rotation must be an explicit firmware migration with an overlap/recovery
  plan; replacing a public key silently is prohibited.

## 6. Release policy

- Ordinary pushes, pull requests and CI runs do not publish OTA releases.
- Development OTA publication is a manual workflow dispatch on
  `experimental`, with an explicit version and signing secret.
- The development release updates the `dev-latest` GitHub Release. The image is
  uploaded before the manifest; a mismatch during replacement must fail
  verification.
- Stable releases may only be published from an approved production state on
  `main`. They are currently disabled.
- GitHub Releases are the current device OTA asset host. Availability and
  quotas are subject to GitHub service limits; no Cloudflare Worker deployment
  is required by the current firmware path.
- The legacy Worker source and its regression tests may remain in the
  repository. Worker source changes are not deployments, and deployment
  requires separate explicit approval.

## 7. Flashing and deployment

- CI may build and publish development flashing packages to the dedicated
  artifact branch.
- Never flash a physical device, deploy the Worker, publish an OTA release or
  promote a production release unless explicitly requested.
- Never overwrite the active OTA slot.
- A partially written inactive slot must never become bootable.
- Keep rollback and recovery paths intact until the replacement is validated.

## 8. Device identity and customer data

- Build-time board profiles are not a substitute for runtime silicon and flash
  identity checks.
- Production OTA must reject unknown MCU families, variants, revisions,
  partition layouts, flash capacities and bootloader ABIs before erase.
- Wi-Fi credentials and local control endpoints must be protected before
  client deployment.
- Do not transmit credentials or private customer data through the OTA path.
- Customer Wi-Fi onboarding must be limited and explicit; future local control
  must have authentication and authorization.

## 9. Production gate

Production promotion requires, at minimum:

1. Persistent anti-rollback/version state and power-loss tests.
2. Runtime MCU/flash/partition identity validation.
3. Production signing-key separation and custody.
4. Physical end-to-end GitHub OTA interoperability and recovery tests.
5. Full download/flash/readback/boot/health-confirm/rollback tests.
6. Authenticated local control and protected Wi-Fi credential storage.
7. Final LED driver, thermal, power and 24/7 reliability qualification.
8. Manufacturing provisioning and recovery procedure.
9. Explicit owner approval to promote and release.
