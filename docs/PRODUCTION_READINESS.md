# Production readiness checklist

Rust is the selected firmware implementation, but the current branch is not a production release.

- [ ] Complete authenticated time bootstrap and replay protection.
- [ ] Pin/validate certificate trust roots and hostnames for all OTA delivery hosts.
- [ ] Implement bounded HTTPS transport and strict HTTP framing.
- [ ] Connect signed metadata and image download to the OTA transaction.
- [ ] Persist monotonic anti-rollback state and verify it across power loss.
- [ ] Validate activation, reboot and first-boot health confirmation end to end.
- [ ] Replace serial Wi-Fi provisioning with customer onboarding.
- [ ] Implement the physical LED driver after electrical interface selection.
- [ ] Define credential storage, Secure Boot and flash-encryption manufacturing policy.
- [ ] Validate continuous 24/7 operation, thermal behavior, reconnects and power interruptions.
- [ ] Approve each physical MCU/module/flash/board profile with manufacturing evidence.

CI builds and emulates firmware. It does not validate physical hardware, flash devices, deploy OTA or approve client releases.
