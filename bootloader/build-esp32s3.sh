#!/bin/sh
# Build the ESP32-S3 second-stage bootloader using the S3-specific ROM,
# startup, and memory-map backend. The selected board profile must be sourced
# by the caller and its generated C header supplied separately.
set -e
cd "$(dirname "$0")"
CC="${CC:-xtensa-esp32s3-elf-gcc}"
ESPTOOL="${ESPTOOL:-esptool.py}"
IDF_PATH="${IDF_PATH:-/opt/esp/idf}"
if [ ! -f "$IDF_PATH/components/hal/esp32s3/include/hal/spi_flash_ll.h" ]; then
    echo "ESP-IDF S3 HAL headers not found under IDF_PATH=$IDF_PATH" >&2
    exit 1
fi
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

# This freestanding backend consumes only the ESP32-S3 HAL's inline register
# helpers, not an ESP-IDF application configuration. The target is selected
# explicitly below; spi_periph.h includes sdkconfig.h only for an ESP32-S2
# conditional. Supply an intentionally empty generated header rather than
# inventing application Kconfig values or depending on a stale sdkconfig.
mkdir -p "$tmp/idf-config"
cat > "$tmp/idf-config/sdkconfig.h" <<'EOF'
#pragma once
/* No application Kconfig options are consumed by this freestanding S3 build. */
EOF
"$CC" -std=gnu11 -Os -mlongcalls -mtext-section-literals -ffreestanding -fno-builtin \
    -fno-jump-tables -fno-tree-switch-conversion -nostdlib -Wall -Werror \
    -Wl,-z,max-page-size=0x100 \
    -T "$IDF_PATH/components/soc/esp32s3/ld/esp32s3.peripherals.ld" \
    -DCONFIG_IDF_TARGET_ESP32S3=1 \
    -I"$tmp/idf-config" \
    -I"$IDF_PATH/components/hal/include" \
    -I"$IDF_PATH/components/hal/platform_port/include" \
    -I"$IDF_PATH/components/hal/esp32s3/include" \
    -I"$IDF_PATH/components/soc/include" \
    -I"$IDF_PATH/components/soc/esp32s3/include" \
    -I"$IDF_PATH/components/soc/esp32s3/register" \
    -I"$IDF_PATH/components/esp_common/include" \
    -DBOOTLOADER_BOARD_PROFILE_HEADER=\"$BOOTLOADER_BOARD_PROFILE_HEADER\" \
    -T platform/esp32s3/boot.ld -o "$tmp/boot.elf" \
    platform/esp32s3/start.S core/boot.c core/image_descriptor.c \
    platform/esp32s3/platform.c platform/esp32s3/runtime.c -lgcc

# The generic xtensa-esp-elf driver defaults to a generic/big-endian
# configuration. The S3 wrapper selects the ESP32-S3 little-endian dynconfig.
# Fail here, before esptool, if the toolchain ever emits the wrong ELF ABI.
python3 - "$tmp/boot.elf" <<'PY'
import pathlib
import struct
import sys

header = pathlib.Path(sys.argv[1]).read_bytes()[:20]
if len(header) != 20 or header[:4] != b"\x7fELF":
    raise SystemExit("S3 bootloader compiler did not produce a valid ELF file")
if header[4] != 1 or header[5] != 1:
    raise SystemExit(
        f"S3 bootloader ELF must be ELF32 little-endian (class={header[4]}, data={header[5]})"
    )
machine = struct.unpack_from("<H", header, 18)[0]
if machine != 0x5E:
    raise SystemExit(
        f"S3 bootloader ELF must target Xtensa (e_machine=0x{machine:04x})"
    )
print("S3 bootloader ELF ABI verified: ELF32 little-endian Xtensa.")
PY

# Audit the linked program headers, not just the final binary size. This
# verifies that the entry stub, active loader, and static data all remain in
# the exact RAM windows reserved by ESP-IDF v5.5 for the second-stage loader.
python3 ../tools/esp32s3/inspect_bootloader_elf.py "$tmp/boot.elf"
if [ -n "${BOOTLOADER_ELF_OUTPUT:-}" ]; then
    cp "$tmp/boot.elf" "$BOOTLOADER_ELF_OUTPUT"
fi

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
