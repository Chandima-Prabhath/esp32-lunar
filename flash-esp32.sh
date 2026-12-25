#!/bin/bash
# USB install: rebuild bootloader, initialize empty v2 boot state and install
# a development-channel OTA v2 image into slot A. Never use tinygo flash.
# Usage: ./flash-esp32.sh [port] [version]
set -e
cd "$(dirname "$0")"
export PATH="$HOME/.local/tinygo/bin:$PATH"
PORT="${1:-/dev/ttyUSB0}"
VERSION="${2:-1}"
ESPTOOL="${ESPTOOL:-esptool}"

./build.sh "$VERSION"
./bootloader/build.sh
go run ./tools/ota release-v2 \
    -unsigned -channel development \
    -bin build/app.bin -elf build/app.elf -version "$VERSION" \
    -board generic-esp32-devkit-30pin \
    -flash-layout lunar-esp32-ab-v1 \
    -hardware-rev-min 0 -hardware-rev-max 0 \
    -minimum-flash-bytes 4194304 -bootloader-abi 1 \
    -mcu-revision-min 301 -mcu-revision-max 301 \
    -o build/dist-v2

head -c 8192 /dev/zero | tr '\\0' '\\377' > build/blank-state.bin
"$ESPTOOL" --chip esp32 --port "$PORT" --baud 460800 write-flash \
    0x1000 bootloader/bootloader.bin \
    0x8000 build/blank-state.bin \
    0x11000 build/dist-v2/app-a.bin
echo "Done. Serial log: tinygo monitor -port=$PORT"
