# ESP32 Lunar engineering and release policies

This document is the repository's authoritative policy index for development,
security, release and manufacturing decisions. It applies to all contributors,
automation, firmware variants and release tooling.

A policy marked **approval required** must not be bypassed by convenience,
schedule pressure, a CI setting, or an undocumented manual procedure. Only the
project owner can grant that approval. Record the decision and its scope in a
reviewed change before implementing it.

## 1. Environment and release boundaries

| Environment | Purpose | Permitted actions |
|---|---|---|
| Development | Normal firmware engineering on `experiment/rust-esp32` | Build, unit test, emulator test, create development packages |
| Emulator | Software and virtual-device validation | Simulate state transitions and failure cases; no physical hardware access |
| Hardware qualification | Explicitly approved prototype testing | Flash a named test board and collect qualification evidence |
| Production | Client devices and manufacturing | Only approved, signed and qualified releases |

- `experiment/rust-esp32` is the active engineering branch.
- Historical `main` and `dev` branches remain untouched unless the owner
  explicitly authorizes a migration or merge.
- CI development artifacts are not production releases and must be labelled as
  development builds.
- A green CI run proves only the checks that actually ran. It does not certify
  physical hardware, manufacturing readiness or production suitability.
- **Approval required:** merge to protected/stable branches, publish a client
  release, deploy OTA infrastructure, or distribute a production image.

## 2. Irreversible hardware operations

**Default: prohibited. Approval required for every class of irreversible
operation.**

Examples include ESP32 eFuse programming, Secure Boot key digest programming,
flash-encryption key or configuration changes, permanent debug/JTAG changes,
and any operation that can permanently change device recovery or identity.

- Physical eFuse burns must remain disabled in
  `firmware/rust/security/efuse-policy.toml`.
- Emulator models must be software-only and must never call a physical eFuse
  peripheral or provisioning API.
- A build feature, environment variable, command-line switch, CI variable or
  configuration edit is not owner approval.
- CI must never enable physical provisioning or provide its acknowledgement.
- Never burn eFuses during routine development, CI, emulator testing, OTA
  testing or ordinary factory flashing.
- Before any approved irreversible operation, provide the exact target chip
  and board, fields to be programmed, irreversible consequences, recovery
  implications, read-back/verification procedure and rollback limitations.
- Require a separate explicit owner authorization for the specific operation.
  Approval for one device or field does not authorize another.
- Keep a manufacturing security-version budget and provisioning record before
  introducing production eFuse programming.

The current build intentionally contains no physical eFuse-burning
implementation. The checked-in guard is a fail-closed safety interlock, not a
latent provisioning command. Enabling a configuration option alone must never
make a physical burn possible.

## 3. Emulator and hardware evidence

- Emulator tests may validate application logic, partition parsing, OTA state
  transitions, simulated boot selection and modeled security-version policy.
- Emulator results must be labelled as software/emulator evidence.
- Emulator success must never be described as proof of actual silicon eFuse
  behavior, Secure Boot enforcement, flash encryption, RF performance,
  electrical safety, thermal performance or physical flash reliability.
- Hardware qualification requires an explicitly approved physical board and
  test plan. Do not infer approval from possession of a connected board.
- Do not flash, erase, reset provisioning state, deploy or run destructive
  tests on user hardware without explicit authorization.
- Record chip model/revision, module, flash size, board profile, firmware
  commit, test procedure and results for hardware qualification.

## 4. Firmware authenticity and OTA

- The Ed25519-signed OTA v2 release descriptor is the firmware authenticity
  authority. The embedded public key is trusted; an unauthenticated transport
  response is not.
- OTA metadata must bind the image digest, size, version, product, hardware
  compatibility and required bootloader/partition information.
- Verify signed metadata and device compatibility before erasing or writing an
  inactive application slot. Verify the complete image digest and flash
  readback before changing boot selection.
- A valid signature alone does not authorize a downgrade. Persistent
  anti-rollback enforcement is required before production OTA is enabled.
- A new image must pass first-boot health checks before it is confirmed.
  Preserve rollback and recovery behavior across power loss and interrupted
  downloads.
- OTA must remain disabled for production until downloader, authenticity,
  compatibility, anti-rollback, activation, recovery and hardware tests are
  complete.
- Never include Wi-Fi credentials, customer secrets or private signing
  material in OTA URLs, metadata, logs or release artifacts.

### Transport policy

- Transport is a delivery mechanism, not the firmware authenticity root.
- Public CA certificate expiry and public network time must not be prerequisites
  for verifying a signed firmware release.
- Do not weaken signature verification because a transport check fails.
- Do not trust an unauthenticated HTTP Date header, DNS answer or network time
  source as a security authority.
- TLS may be used as defence in depth for privacy and interference resistance,
  but certificate validation must fail closed and must not replace OTA
  signature verification.
- Any change to the trust model requires a documented threat-model review and
  explicit owner approval.

## 5. Signing keys and release approval

- The OTA private signing key must never be committed, embedded in firmware,
  placed in a public Worker, or printed in logs.
- CI may verify signatures using public material; it must not gain access to
  the production signing key.
- Production signing must use controlled offline or hardware-backed custody
  with access logging, backup/recovery and rotation/revocation procedures.
- Development signing keys and production signing keys must be separate.
- **Approval required:** create or rotate production keys, sign a stable/client
  release, revoke a production key, or change the embedded trust anchor.
- Treat a compromised signing key as a security incident: stop releases,
  assess exposure, revoke/rotate under the approved recovery procedure and
  document affected firmware.

## 6. MCU, board and partition compatibility

- Never assume all ESP32-family chips, modules or boards are interchangeable.
- Firmware packages must declare and validate supported chip family, variant,
  silicon revision, flash size, board profile, partition layout and required
  bootloader capabilities.
- Unknown or mismatched hardware must fail closed before flash modification.
- A new MCU or board requires an explicit profile and evidence; a successful
  cross-compile or emulator boot is not physical qualification.
- Partition layout changes are migration-sensitive. Validate offsets, sizes,
  alignment, overlap, OTA slot capacity, boot selection and recovery behavior.
- Do not replace the current prototype layout with a production candidate until
  its boot path and OTA behavior are validated.
- **Approval required:** select a manufacturing board/profile, adopt a new
  production partition table, or make an incompatible storage migration.

## 7. Credentials, customer data and local control

- Never log Wi-Fi passwords, private keys, tokens or customer secrets.
- Do not expose credentials through the local control interface, diagnostics,
  crash output, OTA requests or development artifacts.
- Prototype plain-flash credential storage is not production acceptable.
  Production storage protection and reset/reprovisioning behavior must be
  qualified before client release.
- Local control must have a documented access model; being on the LAN must not
  be assumed to mean every peer is trusted.
- Collect and retain only data necessary for device operation and support.
- **Approval required:** add telemetry, remote account access, customer-data
  collection, or a new externally reachable control surface.

## 8. CI, dependencies and repository changes

- CI must run deterministic tests, firmware builds, emulator checks, OTA
  protocol tests and release-package integrity checks relevant to the change.
- CI must never flash physical hardware, deploy production services, publish
  client releases, or program irreversible hardware state.
- Pin critical toolchains, bootloader builders and binary downloads; verify
  checksums/signatures for downloaded build tools.
- Keep Cargo dependency resolution locked and commit the workspace lockfile.
- Batch related changes into coherent commits and monitor every resulting CI
  run to completion. Fix regressions before continuing.
- Do not delete historical branches, recovery material, release artifacts or
  migration references without an explicit reason and approval.
- Changes to this policy document or the eFuse safety policy must trigger CI.

## 9. Production release gate

A production release is blocked until all applicable items are complete and
reviewed:

1. Approved physical MCU/module/board and flash profile.
2. Approved bootloader, partition layout and recovery procedure.
3. Signed OTA v2 metadata and controlled production signing-key custody.
4. Complete downloader, compatibility checks, persistent anti-rollback and
   first-boot confirmation.
5. Qualified Secure Boot and flash-encryption policy, including manufacturing
   provisioning and recovery.
6. Protected credential storage and customer Wi-Fi onboarding.
7. Physical LED driver, electrical limits and thermal validation.
8. Power-loss, interrupted-update, reconnect, brownout and long-duration tests.
9. Hardware qualification evidence and explicit owner release approval.

The checklist in `docs/PRODUCTION_READINESS.md` tracks implementation status.
This policy defines the rules; the checklist records whether the work is done.

## 10. Changing this policy

Policy changes must be deliberate, reviewed and described in the commit. A
change that weakens a safety boundary must explain:

- The exact rule being changed and why.
- The threat or failure mode introduced or removed.
- The scope, affected hardware and release channels.
- Required tests and recovery plan.
- Whether explicit owner approval is required.

Never silently weaken a policy to make a build or test pass. If implementation
and policy disagree, stop and resolve the discrepancy before proceeding.
