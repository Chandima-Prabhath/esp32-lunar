#!/bin/sh
# Generates bootloader/bootloader.bin from source.
# Needs the selected profile environment, Xtensa GCC, and esptool.
set -e
cd "$(dirname "$0")"
CC="${CC:-xtensa-esp32-elf-gcc}"
ESPTOOL="${ESPTOOL:-esptool}"
: "${MCU_PLATFORM:?source the selected board flash-layout.env first}"
if [ "$MCU_PLATFORM" != "esp32" ]; then
    echo "MCU platform $MCU_PLATFORM has no bootloader backend in this script" >&2
    exit 1
fi
: "${ESPTOOL_FLASH_SIZE:?source the selected board flash-layout.env first}"
: "${BOOTLOADER_OFFSET:?source the selected board flash-layout.env first}"
: "${BOOT_STATE_OFFSET:?source the selected board flash-layout.env first}"
FLASH_SIZE="$ESPTOOL_FLASH_SIZE"
BOOT_OFFSET="$BOOTLOADER_OFFSET"
STATE_OFFSET="$BOOT_STATE_OFFSET"
tmp=$(mktemp -d)
"$CC" -std=c11 -Os -mlongcalls -mtext-section-literals -ffreestanding -fno-builtin \
    -fno-jump-tables -fno-tree-switch-conversion -nostdlib -Wall -Werror \
    -T platform/esp32/boot.ld -o "$tmp/boot.elf" platform/esp32/start.S core/boot.c core/image_descriptor.c platform/esp32/platform.c -lgcc
esptool_version=$("$ESPTOOL" version 2>/dev/null || true)
if printf '%s' "$esptool_version" | grep -Eq 'v?5\.'; then
    "$ESPTOOL" --chip esp32 elf2image --flash-mode dio --flash-freq 40m --flash-size "$FLASH_SIZE" \
        -o bootloader.bin "$tmp/boot.elf"
else
    "$ESPTOOL" --chip esp32 elf2image --flash_mode dio --flash_freq 40m --flash_size "$FLASH_SIZE" \
        -o bootloader.bin "$tmp/boot.elf"
fi
size=$(wc -c < bootloader.bin)
max_size=$((STATE_OFFSET - BOOT_OFFSET))
if [ "$size" -gt "$max_size" ]; then
    echo "bootloader is $size bytes; maximum before boot-state sectors is $max_size" >&2
    exit 1
fi
rm -rf "$tmp"
