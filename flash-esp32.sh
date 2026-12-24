#!/bin/bash
# USB install: bootloader, empty boot state and firmware in slot A.
# Do not use "tinygo flash" any more: it would overwrite the bootloader.
# Usage: ./flash-esp32.sh [port] [version]
set -e
cd "$(dirname "$0")"
export PATH="$HOME/.local/tinygo/bin:$PATH"
PORT="${1:-/dev/ttyUSB0}"
VERSION="${2:-0}"
ESPTOOL="${ESPTOOL:-esptool}" # pip install esptool

./build.sh "$VERSION"
env -u OTA_PRIVATE_KEY go run ./tools/ota release -bin build/app.bin -elf build/app.elf -version "$VERSION" -o build/dist
head -c 8192 /dev/zero | tr '\0' '\377' > build/blank-state.bin
"$ESPTOOL" --chip esp32 --port "$PORT" --baud 460800 write-flash \
    0x1000 bootloader/bootloader.bin \
    0x8000 build/blank-state.bin \
    0x11000 build/dist/app-a.bin
echo "Done. Serial log: tinygo monitor -port=$PORT"
