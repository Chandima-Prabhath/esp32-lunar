# Native ESP-IDF firmware foundation

This is the clean native ESP-IDF application for the Moon Lamp product.

## Toolchain

- ESP-IDF: v6.1.1
- Target: classic ESP32
- Language: C
- CI image: official `espressif/idf:v6.1.1` container

Build from this directory in an activated ESP-IDF environment:

```sh
idf.py build
idf.py size
```

## Current scope

The application currently:

- reports application/framework version, chip identity, reset reason and physical flash capacity;
- initializes the dedicated `nvs_product` partition without automatic erase;
- loads the bounded, versioned Wi-Fi credential record and never logs credential contents;
- starts native ESP-IDF station-only Wi-Fi when saved credentials exist;
- exposes a read-only connectivity state snapshot: stopped, connecting, online or reconnecting;
- considers the station online only after IPv4 acquisition, not merely Wi-Fi association;
- reconnects after station disconnect with exponential backoff capped at 30 seconds;
- keeps Wi-Fi driver credential storage in RAM so product NVS remains the authoritative copy.

It does not yet implement customer provisioning, a recovery input, local control, mDNS, OTA transport, production security or lamp output. The station-only hardware test sequence and safety constraints are documented in [the connectivity hardware qualification plan](../../docs/CONNECTIVITY_HARDWARE_QUALIFICATION.md). If no valid credentials exist, networking remains stopped; no setup AP is started. The recovery input is intentionally not assigned until the production board interface is selected.

## Persistence and security

The `nvs_product` partition is separate from framework NVS. The credential record is a bounded binary format stored as one NVS blob. NVS initialization/corruption errors are reported without automatically erasing data.

This development build uses unencrypted NVS. Credentials are plaintext in flash and are not protected against physical flash access. No Secure Boot, Flash Encryption, NVS encryption, production key provisioning or eFuse operation is enabled.

## Partition layout

The 4 MiB prototype configuration uses two 1700 KiB OTA app slots, an 8 KiB `otadata` partition, 24 KiB system NVS, 32 KiB product NVS, a reserved 4 KiB `nvs_keys` partition and unallocated flash reserve. CI decodes and validates the generated partition table and checks app/bootloader size budgets.

This is a development capacity candidate, not a production-qualified partition table. App growth, NVS encryption/key storage, Secure Boot V2 bootloader size, recovery and manufacturing requirements still need validation. The `nvs_keys` partition is reserved only; it does not provide confidentiality in this build.
