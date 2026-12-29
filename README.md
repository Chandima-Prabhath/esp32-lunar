# ESP32 Lunar

ESP32 Lunar is the firmware for the Moon Lamp product. The approved direction is a **requirements-led rebuild using native Espressif ESP-IDF (C/C++)**.

## Repository map

- `firmware/esp-idf/`: planned native ESP-IDF application; not yet implemented.
- `firmware/rust/`: previous prototype, consulted only for product behavior, known failures, safety goals and measured hardware facts. It is not an architectural template.
- `docs/ESP_IDF_MIGRATION.md`: product requirements and rebuild acceptance gates.
- `docs/ESP_IDF_ARCHITECTURE.md`: proposed native ESP-IDF design.
- `docs/PRODUCT_REQUIREMENTS_AUDIT.md`: extracted product behavior, risks and prototype evidence.

## Branch model

- `esp-idf/rebuild`: active native rebuild branch.
- `experimental`: preserved previous engineering baseline and migration decision history.
- `dev`: integration branch.
- `main`: production branch; promotion requires explicit approval and qualification.

## Platform direction

ESP-IDF should be used natively and idiomatically. Product requirements determine what the firmware must do; ESP-IDF determines how it is implemented. Do not mechanically port Rust modules, task structure, protocols, buffers, partitions or workarounds.

## Product goals

- Straightforward and secure customer Wi-Fi onboarding.
- Reliable 24/7 standalone lamp operation with Wi-Fi control.
- Responsive local dashboard/control experience and practical device discovery.
- Safe persistent configuration and recovery.
- Authenticated, compatibility-checked, integrity-verified OTA with rollback.
- Hardware-profile gating for different MCU/module/flash variants.
- Measured memory, watchdog, power and thermal margins.

## Status

The native ESP-IDF rebuild is approved. Product requirements are captured and the architecture is proposed; implementation and physical qualification are pending. CI success alone does not authorize flashing or production deployment.

## Safety

No physical flashing, OTA deployment, signing-key operation, eFuse programming or production release without explicit approval.
