#!/bin/sh
# Rebuilds bootloader.bin. Needs xtensa-esp32-elf-gcc (or xtensa-esp-elf-gcc) and esptool.
# Only needed if you change the bootloader; the built file is committed.
set -e
cd "$(dirname "$0")"
CC="${CC:-xtensa-esp32-elf-gcc}"
ESPTOOL="${ESPTOOL:-esptool}"
: "${ESPTOOL_FLASH_SIZE:?source the selected board flash-layout.env first}"
: "${BOOTLOADER_OFFSET:?source the selected board flash-layout.env first}"
: "${BOOT_STATE_OFFSET:?source the selected board flash-layout.env first}"
FLASH_SIZE="$ESPTOOL_FLASH_SIZE"
BOOT_OFFSET="$BOOTLOADER_OFFSET"
STATE_OFFSET="$BOOT_STATE_OFFSET"
tmp=$(mktemp -d)
"$CC" -std=c11 -Os -mlongcalls -mtext-section-literals -ffreestanding -fno-builtin \
    -fno-jump-tables -fno-tree-switch-conversion -nostdlib -Wall -Werror \
    -T boot.ld -o "$tmp/boot.elf" start.S boot.c -lgcc
"$ESPTOOL" --chip esp32 elf2image --flash-mode dio --flash-freq 40m --flash-size "$FLASH_SIZE" \
    -o bootloader.bin "$tmp/boot.elf"
size=$(wc -c < bootloader.bin)
max_size=$((STATE_OFFSET - BOOT_OFFSET))
if [ "$size" -gt "$max_size" ]; then
    echo "bootloader is $size bytes; maximum before boot-state sectors is $max_size" >&2
    exit 1
fi
rm -rf "$tmp"
