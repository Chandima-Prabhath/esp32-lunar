# ESP32 Lunar

ESP32 Lunar is the firmware platform for the Moon Lamp product. The active device-firmware migration is to **native Espressif ESP-IDF (C/C++)** under `firmware/esp-idf/`. The previous Rust/esp-hal/Embassy implementation is retained as a read-only engineering reference during migration; it is not the target runtime.

## Repository map

- `firmware/esp-idf/`: native ESP-IDF application (active migration target).
- `firmware/rust/`: previous prototype implementation, retained temporarily for behavioral and protocol reference only.
- `firmware/rust/boards/`: historical board profiles and partition evidence; migrate authoritative geometry into the ESP-IDF project before retiring this directory.
- `relay/`: legacy Cloudflare Worker source; not assumed to be part of the new OTA architecture.
- `docs/`: architecture, migration, validation, release and production-status documentation.
- `POLICIES.md`: engineering, security, release and manufacturing rules.

## Branch model

- `experimental`: active engineering and migration.
- `dev`: integration branch.
- `main`: production branch; promotion requires explicit approval and qualification.

## Platform direction

- Native ESP-IDF, pinned to a reviewed stable release.
- ESP-IDF owns Wi-Fi, TCP/IP, DNS, HTTP server/client, TLS, NVS, timers/tasks and OTA flash operations.
- Use Espressif's supported components before introducing third-party networking stacks.
- Keep product behavior separated from board-specific GPIO, LED-driver and hardware identity configuration.
- The first physical target remains the classic ESP32 prototype with 4 MiB flash. Other MCU families require explicit board profiles and qualification.

## Product requirements to preserve

- Credential-only customer Wi-Fi onboarding with captive portal and safe recovery.
- Local dashboard and API, with bounded requests and authenticated state-changing operations before production.
- Versioned persistent configuration and safe credential replacement.
- Signed OTA metadata, image digest verification, inactive-slot installation, boot validation and rollback.
- Runtime hardware compatibility checks; unknown or mismatched hardware must fail closed.
- 24/7 operation with measured memory, watchdog, current and thermal margins.

## Migration status

The migration plan and acceptance gates are in [ESP-IDF migration plan](docs/ESP_IDF_MIGRATION.md). No ESP-IDF image has been physically flashed or qualified yet. The existing Rust firmware is not a production release and remains untouched as historical reference until the ESP-IDF implementation has passed its replacement gates.

## Safety boundaries

CI success is not physical qualification. No physical flashing, OTA deployment, signing-key operation, eFuse programming or production release is permitted without explicit approval. See [production readiness](docs/PRODUCTION_READINESS.md) and [technical debt](docs/TECH_DEBT.md).
