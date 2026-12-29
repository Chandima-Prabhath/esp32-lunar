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

The initial application deliberately does only platform bring-up and baseline diagnostics:

- reports the application and ESP-IDF versions;
- reports chip core count, silicon revision and feature flags;
- detects physical flash capacity;
- reports reset reason and initial free/minimum heap.

It does not initialize Wi-Fi, create FreeRTOS application tasks, drive an LED, enable OTA, or configure production security. A host-tested, versioned Wi-Fi credential-record codec defines bounded serialization only; it is not connected to NVS or the Wi-Fi driver and does not provide encryption.

## Partition layout

The initial 4 MiB prototype configuration uses ESP-IDF's two-large-OTA-slot layout (two 1700 KiB app slots), an 8 KiB `otadata` partition, and application rollback. The partition-table offset is `0x10000` to reserve more room for the bootloader's future security configuration. CI decodes and validates the generated partition table and checks app/bootloader size budgets. This is a development capacity candidate, not a production-qualified partition table; app growth, NVS encryption/key storage, Secure Boot V2 bootloader size, recovery, and manufacturing requirements still need validation.

The baseline does not enable Secure Boot, Flash Encryption, production signing, eFuse changes, or deployment. No hardware flashing or OTA installation is part of this project stage.
