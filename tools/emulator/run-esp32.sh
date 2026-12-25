#!/bin/sh
set -eu

ROOT="$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)"
cd "$ROOT"

PROFILE="${BOARD_PROFILE:-boards/generic-esp32-devkit-30pin/firmware-profile.json}"
ESPTOOL="${ESPTOOL:-esptool}"
ESP_EMU="${ESP_EMU:-esp-emu}"
PYTHON="${PYTHON:-python3}"

if [ ! -f "$PROFILE" ]; then
    echo "Board profile not found: $PROFILE" >&2
    exit 1
fi
. "$(dirname "$PROFILE")/flash-layout.env"

for file in build/app.bin build/app.elf bootloader/bootloader.bin; do
    if [ ! -f "$file" ]; then
        echo "Required build output is missing: $file" >&2
        echo "Build the firmware and bootloader before running the emulator." >&2
        exit 1
    fi
done

"$PYTHON" -m py_compile tools/emulator/make_esp32_efuse.py
"$PYTHON" tools/emulator/make_esp32_efuse.py -o build/esp32-emulator.efuse

go run ./tools/ota release-v2 \
    -bin build/app.bin -elf build/app.elf \
    -version 1 -expected-channel development \
    -profile "$PROFILE" -unsigned -o build/emulator-dist

head -c "$((FLASH_SECTOR_SIZE_BYTES * 2))" /dev/zero | tr '\000' '\377' > build/emulator-blank-state.bin

FLASH_IMAGE="build/esp32-emulator-flash.bin"
"$ESPTOOL" --chip esp32 merge-bin \
    --pad-to-size "$ESPTOOL_FLASH_SIZE" \
    --output "$FLASH_IMAGE" \
    "$BOOTLOADER_OFFSET" bootloader/bootloader.bin \
    "$BOOT_STATE_OFFSET" build/emulator-blank-state.bin \
    "$SLOT_A_OFFSET" build/emulator-dist/app-a.bin

LOG="build/esp32-emulator.log"
set +e
"$ESP_EMU" --chip esp32 \
    --psram-size 0 \
    --firmware "$FLASH_IMAGE" \
    --efuse build/esp32-emulator.efuse \
    --exit-on "Firmware version" \
    --timeout 20s > "$LOG" 2>&1
STATUS=$?
set -e

cat "$LOG"
if [ "$STATUS" -ne 0 ]; then
    echo "ESP32 emulator exited with status $STATUS" >&2
    exit "$STATUS"
fi
if ! grep -Fq "Firmware version" "$LOG"; then
    echo "ESP32 did not reach TinyGo main(); expected the 'Firmware version' marker." >&2
    exit 1
fi

echo "ESP32 emulation passed: ROM -> OTA bootloader -> TinyGo startup -> main()."
