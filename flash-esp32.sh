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
ESPTOOL="${ESPTOOL:-esptool}"

if [ ! -f "$PROFILE" ]; then
    echo "board profile not found: $PROFILE" >&2
    exit 1
fi
go run ./tools/board generate -profile "$PROFILE"
. "$(dirname "$PROFILE")/flash-layout.env"
export ESPTOOL_FLASH_SIZE TINYGO_TARGET BOOTLOADER_OFFSET BOOT_STATE_OFFSET
./build.sh "$VERSION"
if command -v xtensa-esp32-elf-gcc >/dev/null 2>&1; then
    sh ./bootloader/build.sh
elif command -v docker >/dev/null 2>&1; then
    docker run --rm \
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

# Write the bootloader and initialize the boot-state sectors first. The app is
# then written independently in sector-aligned chunks so a failed transfer
# only needs to retry its current chunk.
"$ESPTOOL" --chip esp32 --port "$PORT" --baud 115200 --no-stub write-flash \
    "$BOOTLOADER_OFFSET" bootloader/bootloader.bin \
    "$BOOT_STATE_OFFSET" build/blank-state.bin

APP_IMAGE="build/dist-v2/app-a.bin"
CHUNK_SIZE_BYTES=65536
MAX_CHUNK_ATTEMPTS=3
PROGRESS_FILE="build/flash-progress.txt"
CHUNK_FILE="build/flash-chunk.bin"
APP_SIZE_BYTES="$(wc -c < "$APP_IMAGE" | tr -d ' ')"
APP_SHA256="$(sha256sum "$APP_IMAGE" | awk '{print $1}')"
SLOT_A_OFFSET_BYTES="$((SLOT_A_OFFSET))"
NEXT_OFFSET_BYTES=0

# Resume only when the checkpoint belongs to this exact image and slot.
# The checkpoint is advanced only after esptool has completed its write and
# its built-in flash verification successfully.
if [ -f "$PROGRESS_FILE" ]; then
    read -r SAVED_SHA256 SAVED_SLOT_OFFSET SAVED_NEXT_OFFSET < "$PROGRESS_FILE" || true
    case "$SAVED_NEXT_OFFSET" in
        ''|*[!0-9]*) SAVED_NEXT_OFFSET=0 ;;
    esac
    if [ "$SAVED_SHA256" = "$APP_SHA256" ] &&
       [ "$SAVED_SLOT_OFFSET" = "$SLOT_A_OFFSET_BYTES" ] &&
       [ "$SAVED_NEXT_OFFSET" -le "$APP_SIZE_BYTES" ] &&
       { [ "$SAVED_NEXT_OFFSET" -eq "$APP_SIZE_BYTES" ] || [ "$((SAVED_NEXT_OFFSET % CHUNK_SIZE_BYTES))" -eq 0 ]; }; then
        NEXT_OFFSET_BYTES="$SAVED_NEXT_OFFSET"
        echo "Resuming application flash at $NEXT_OFFSET_BYTES / $APP_SIZE_BYTES bytes"
    else
        echo "Ignoring stale or invalid flash checkpoint; starting application from the beginning"
    fi
fi

while [ "$NEXT_OFFSET_BYTES" -lt "$APP_SIZE_BYTES" ]; do
    CHUNK_INDEX="$((NEXT_OFFSET_BYTES / CHUNK_SIZE_BYTES))"
    CHUNK_OFFSET_BYTES="$((SLOT_A_OFFSET_BYTES + NEXT_OFFSET_BYTES))"
    CHUNK_OFFSET_HEX="$(printf '0x%x' "$CHUNK_OFFSET_BYTES")"
    dd if="$APP_IMAGE" of="$CHUNK_FILE" bs="$CHUNK_SIZE_BYTES" skip="$CHUNK_INDEX" count=1 status=none
    CHUNK_SIZE_ACTUAL="$(wc -c < "$CHUNK_FILE" | tr -d ' ')"
    CHUNK_END_BYTES="$((NEXT_OFFSET_BYTES + CHUNK_SIZE_ACTUAL))"
    echo "Flashing app chunk: image bytes $NEXT_OFFSET_BYTES-$((CHUNK_END_BYTES - 1)) of $APP_SIZE_BYTES at $CHUNK_OFFSET_HEX"

    ATTEMPT=1
    while ! "$ESPTOOL" --chip esp32 --port "$PORT" --baud 115200 --no-stub write-flash \
        "$CHUNK_OFFSET_HEX" "$CHUNK_FILE"; do
        if [ "$ATTEMPT" -ge "$MAX_CHUNK_ATTEMPTS" ]; then
            echo "Chunk failed after $MAX_CHUNK_ATTEMPTS attempts. Progress is saved; rerun this script to resume." >&2
            exit 1
        fi
        ATTEMPT="$((ATTEMPT + 1))"
        echo "Chunk write failed; reconnecting and retrying attempt $ATTEMPT/$MAX_CHUNK_ATTEMPTS..." >&2
        sleep 2
    done

    NEXT_OFFSET_BYTES="$CHUNK_END_BYTES"
    CHECKPOINT_TMP="$PROGRESS_FILE.tmp"
    printf '%s %s %s\n' "$APP_SHA256" "$SLOT_A_OFFSET_BYTES" "$NEXT_OFFSET_BYTES" > "$CHECKPOINT_TMP"
    mv "$CHECKPOINT_TMP" "$PROGRESS_FILE"
done

rm -f "$PROGRESS_FILE" "$CHUNK_FILE"
echo "Application written and verified in sector-aligned chunks."
echo "Done. Serial log: tinygo monitor -port=$PORT"
