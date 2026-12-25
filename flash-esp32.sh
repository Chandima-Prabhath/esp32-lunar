#!/bin/bash
# USB install: rebuild bootloader, initialize empty v2 boot state and install
# a development-channel OTA v2 image into slot A. Never use tinygo flash.
# Usage: ./flash-esp32.sh [port] [version]
set -e
cd "$(dirname "$0")"
export PATH="$HOME/.local/tinygo/bin:$PATH"
PORT="${1:-/dev/ttyUSB0}"
VERSION="${2:-1}"
PROFILE="${3:-boards/generic-esp32-devkit-30pin/firmware-profile.json}"
ESPTOOL="${ESPTOOL:-esptool}"

if [ ! -f "$PROFILE" ]; then
    echo "board profile not found: $PROFILE" >&2
    exit 1
fi
go run ./tools/board generate -profile "$PROFILE"
. "$(dirname "$PROFILE")/flash-layout.env"
export ESPTOOL_FLASH_SIZE TINYGO_TARGET BOOTLOADER_OFFSET BOOT_STATE_OFFSET
./build.sh "$VERSION"
./bootloader/build.sh
go run ./tools/ota release-v2 \
    -unsigned \
    -bin build/app.bin -elf build/app.elf -version "$VERSION" -expected-channel development \
    -profile boards/generic-esp32-devkit-30pin/firmware-profile.json \
    -o build/dist-v2

head -c "$((FLASH_SECTOR_SIZE_BYTES * 2))" /dev/zero | tr '\0' '\377' > build/blank-state.bin
"$ESPTOOL" --chip esp32 --port "$PORT" --baud 460800 --no-stub write-flash \
    "$BOOTLOADER_OFFSET" bootloader/bootloader.bin \
    "$BOOT_STATE_OFFSET" build/blank-state.bin \
    "$SLOT_A_OFFSET" build/dist-v2/app-a.bin
echo "Done. Serial log: tinygo monitor -port=$PORT"
