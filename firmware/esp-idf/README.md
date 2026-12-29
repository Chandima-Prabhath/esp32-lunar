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

It does not initialize Wi-Fi, create FreeRTOS application tasks, drive an LED, enable OTA, or configure production security. Those capabilities will be added only after their design and acceptance criteria are established.

## Partition layout

No custom partition table is committed yet. The framework's default build configuration is temporary and is used only to establish a reproducible application-size baseline. It is not the final OTA layout and must not be treated as a production flashing package.

The final layout will be designed after measuring the native application and deciding the recovery/security partition requirements. No hardware flashing or deployment is part of this project stage.
