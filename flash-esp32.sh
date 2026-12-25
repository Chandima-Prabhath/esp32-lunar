#!/bin/bash
# USB install: rebuild bootloader, initialize empty v2 boot state and install
# a development-channel OTA v2 image into slot A. Never use tinygo flash.
# Usage: ./flash-esp32.sh [port] [version] [firmware-profile.json]
set -e
cd "$(dirname "$0")"
export PATH="$HOME/.local/tinygo/bin:$PATH"
PORT="${1:-/dev/ttyUSB0}"
VERSION="${2:-1}"
PROFILE="${3:-boards/generic-esp32-devkit-30pin/firmware-profile.json}"

if [ ! -f "$PROFILE" ]; then
    echo "board profile not found: $PROFILE" >&2
    exit 1
fi
go run ./tools/board generate -profile "$PROFILE"
. "$(dirname "$PROFILE")/flash-layout.env"
if [ "$MCU_PLATFORM" != "esp32" ]; then
    echo "MCU platform $MCU_PLATFORM is not supported by flash-esp32.sh yet" >&2
    exit 1
fi
export MCU_PLATFORM ESPTOOL_FLASH_SIZE TINYGO_TARGET BOOTLOADER_OFFSET BOOT_STATE_OFFSET
./build.sh "$VERSION"
if command -v xtensa-esp32-elf-gcc >/dev/null 2>&1; then
    sh ./bootloader/build.sh
elif command -v docker >/dev/null 2>&1; then
    docker run --rm \
        -e MCU_PLATFORM="$MCU_PLATFORM" \
        -e ESPTOOL_FLASH_SIZE="$ESPTOOL_FLASH_SIZE" \
        -e BOOTLOADER_OFFSET="$BOOTLOADER_OFFSET" \
        -e BOOT_STATE_OFFSET="$BOOT_STATE_OFFSET" \
        -v "$PWD:/project:Z" -w /project espressif/idf:release-v5.5 \
        bash -lc 'CC=xtensa-esp32-elf-gcc ESPTOOL=esptool.py sh ./bootloader/build.sh'
else
    echo "bootloader build requires xtensa-esp32-elf-gcc or Docker" >&2
    exit 1
fi
go run ./tools/ota release-v2 \
    -unsigned \
    -bin build/app.bin -elf build/app.elf -version "$VERSION" -expected-channel development \
    -profile "$PROFILE" \
    -o build/dist-v2

head -c "$((FLASH_SECTOR_SIZE_BYTES * 2))" /dev/zero | tr '\0' '\377' > build/blank-state.bin

# Keep one ROM-loader connection open for the bootloader, state sectors, and
# application chunks. The helper reconnects only after a failed operation.
# 460800 baud is the highest rate validated on the current development board.
FLASH_BAUD="${FLASH_BAUD:-460800}"
FLASH_CHUNK_SIZE_BYTES="${FLASH_CHUNK_SIZE_BYTES:-65536}"
FLASH_MAX_ATTEMPTS="${FLASH_MAX_ATTEMPTS:-3}"

python3 tools/flash/write_chunks.py \
    --port "$PORT" \
    --baud "$FLASH_BAUD" \
    --bootloader-offset "$BOOTLOADER_OFFSET" \
    --bootloader bootloader/bootloader.bin \
    --state-offset "$BOOT_STATE_OFFSET" \
    --state-image build/blank-state.bin \
    --app-offset "$SLOT_A_OFFSET" \
    --app-image build/dist-v2/app-a.bin \
    --chunk-size "$FLASH_CHUNK_SIZE_BYTES" \
    --max-attempts "$FLASH_MAX_ATTEMPTS" \
    --progress-file build/flash-progress.txt
