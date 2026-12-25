# ESP32 boot emulation

The firmware CI runs the **same merged flash image** intended for the physical
ESP32 through Espressif's `esp-emu` before publishing a development release.

We use `esp-emu` rather than wiring the ESP-IDF QEMU integration into this
TinyGo project. The linked QEMU guide is valid, but its `idf.py qemu` workflow
is centred on ESP-IDF applications. `esp-emu` is a better fit here because it
boots the original ESP32 revision-3 mask ROM, accepts a merged flash image, and
can execute our custom second-stage bootloader and TinyGo application without
rebuilding them as an ESP-IDF project.

## What the automated test covers

The test assembles a 4 MB flash image with the project's real offsets:

- custom second-stage bootloader at `0x1000`;
- blank A/B boot-state sectors at `0x8000`;
- OTA-v2 development application in slot A at `0x11000`;
- erased flash everywhere else.

It supplies an emulator-only eFuse fixture matching the detected ESP32-D0WD-V3
revision 3.1 and package ID. That fixture is a local file consumed by the
emulator; it is **not** written to a physical chip.

The test succeeds only when UART output reaches `Firmware version`, which is
printed from TinyGo `main()` after the ROM and custom bootloader have handed
control to the application. A crash, invalid image, failed boot-state selection,
or failed TinyGo startup therefore fails CI.

## Run locally

Prerequisites:

- the project's pinned TinyGo toolchain;
- the ESP-IDF container/toolchain used by `bootloader/build.sh`;
- `esptool 5.5.0`;
- Espressif `esp-emu 1.6.0`.

After building `build/app.bin`, `build/app.elf`, and
`bootloader/bootloader.bin`, run:

```sh
sh tools/emulator/run-esp32.sh
```

The script creates its merged flash image, eFuse fixture, and log under
`build/`. It does not open a serial port, access a USB device, flash hardware,
or burn physical eFuses.

## Flash-mapped image layout invariant

TinyGo's ESP32 startup maps DROM and IROM through 64 KiB flash-MMU pages. The
OTA-v2 descriptor occupies 128 bytes immediately after the 24-byte ESP image
header. Inserting it shifts the flash payloads, so the packager must also move
the DROM payload to a new 64 KiB boundary, insert the matching gap after the
RAM-image hash, and update `_drom_flash_addr`. IROM then follows DROM using
TinyGo's page-count rule.

The host regression test checks both A and B slot images: the embedded DROM
pointer, the actual DROM and IROM payload offsets, the ESP image checksum, and
the appended RAM-image SHA-256. The emulator then checks that the complete
image boots through TinyGo `main()`.

## What emulation does not prove

A pass is strong evidence that the ROM-to-application boot path, image layout,
and software startup work with the emulated ESP32 rev-3 model. It does not prove
the physical board's flash-chip timing, crystal configuration, power integrity,
USB/serial signal quality, GPIO wiring, LED electrical behaviour, thermal
performance, or RF performance. Those remain one-time or milestone-based
physical integration checks after the emulator and host tests pass.

The emulator is intended to reduce unnecessary physical flash cycles, not to
replace the final hardware test.
