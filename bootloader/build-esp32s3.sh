#!/bin/sh
# Build the ESP32-S3 second-stage bootloader using the S3-specific ROM,
# startup, and memory-map backend. The selected board profile must be sourced
# by the caller and its generated C header supplied separately.
set -e
cd "$(dirname "$0")"
CC="${CC:-xtensa-esp-elf-gcc}"
ESPTOOL="${ESPTOOL:-esptool.py}"
: "${MCU_PLATFORM:?source the selected S3 board flash-layout.env first}"
: "${ESPTOOL_FLASH_SIZE:?source the selected S3 board flash-layout.env first}"
: "${BOOTLOADER_OFFSET:?source the selected S3 board flash-layout.env first}"
: "${BOOT_STATE_OFFSET:?source the selected S3 board flash-layout.env first}"
: "${BOOTLOADER_BOARD_PROFILE_HEADER:?set the generated S3 board profile header}"
if [ "$MCU_PLATFORM" != "esp32s3" ]; then
    echo "S3 bootloader requires MCU_PLATFORM=esp32s3" >&2
    exit 1
fi
if [ "$BOOTLOADER_OFFSET" -ne 0 ]; then
    echo "ESP32-S3 second-stage bootloader must start at flash offset 0" >&2
    exit 1
fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT HUP INT TERM
"$CC" -std=c11 -Os -mlongcalls -mtext-section-literals -ffreestanding -fno-builtin \
    -fno-jump-tables -fno-tree-switch-conversion -nostdlib -Wall -Werror \
    -DBOOTLOADER_BOARD_PROFILE_HEADER=\"$BOOTLOADER_BOARD_PROFILE_HEADER\" \
    -T platform/esp32s3/boot.ld -o "$tmp/boot.elf" \
    platform/esp32s3/start.S core/boot.c core/image_descriptor.c \
    platform/esp32s3/platform.c platform/esp32s3/runtime.c -lgcc
esptool_version=$("$ESPTOOL" version 2>/dev/null || true)
if printf '%s' "$esptool_version" | grep -Eq 'v?5\.'; then
    "$ESPTOOL" --chip esp32s3 elf2image --flash-mode dio --flash-freq 40m --flash-size "$ESPTOOL_FLASH_SIZE" \
        -o bootloader-esp32s3.bin "$tmp/boot.elf"
else
    "$ESPTOOL" --chip esp32s3 elf2image --flash_mode dio --flash_freq 40m --flash_size "$ESPTOOL_FLASH_SIZE" \
        -o bootloader-esp32s3.bin "$tmp/boot.elf"
fi
size=$(wc -c < bootloader-esp32s3.bin)
max_size=$((BOOT_STATE_OFFSET - BOOTLOADER_OFFSET))
if [ "$size" -gt "$max_size" ]; then
    echo "S3 bootloader is $size bytes; maximum before boot-state sectors is $max_size" >&2
    exit 1
fi
printf 'ESP32-S3 bootloader built: %s bytes (maximum %s)\n' "$size" "$max_size"
