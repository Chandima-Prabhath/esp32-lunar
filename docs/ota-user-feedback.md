# User-facing device status and OTA feedback

## Goals

The lamp has no display. Its onboard blue LED is the first prototype status
channel; serial logs remain diagnostic-only. The local HTTP interface will
later expose the same status model for detailed progress and recovery guidance.

## Status ownership

`lunar_core::status::StatusModel` is the allocation-free source of truth.
Network, OTA, LED and HTTP adapters must not maintain independent interpretations
of device/update state. Consumers read a snapshot; only the owning firmware
orchestrator publishes transitions.

The model deliberately has no GPIO, timer, HTTP or logging dependency, so its
transition and progress rules can be host-tested without hardware.

## OTA phases

1. Checking
2. Downloading (byte count and optional trusted total length)
3. Verifying (signed metadata and image digest)
4. Installing (inactive-slot erase/write)
5. Restarting
6. CheckingCandidate (new boot and startup health)
7. Complete (only after candidate confirmation)

A percentage is available only when the transport supplies a non-zero,
trustworthy total length. Verification, installation, reboot and candidate
health are activity states, not fabricated percentages.

Failures are represented by stable categories. The UI may provide friendly
text while serial diagnostics retain detailed internal errors.

## Prototype blue LED

The classic ESP32 chip family does not define an onboard LED pin. GPIO and
electrical polarity belong to the actual development-board schematic/profile.
Do not assume GPIO2 or active-high. Before enabling physical LED output, verify
the prototype board's LED net, GPIO, polarity and any boot-strapping conflict.
Keep the generic status model independent of this board-specific mapping.

The initial LED mapping should be quiet during normal operation, use distinct
non-blocking patterns for setup/connectivity/update/failure, and never interfere
with BOOT GPIO0, OTA networking, flash writes or startup health.

## Reliability rules

- Status indication must never block networking, flash operations or the
  Embassy executor.
- OTA progress must reflect observed bytes, not elapsed-time estimates.
- A failure must remain distinguishable from success and must not activate an
  unverified candidate.
- Preserve the user's saved lighting configuration; status indication is a
  separate channel and must not modify lamp settings.
- Keep serial logging available for developers, but never require it for
  customer operation.
