#!/bin/sh
# Boot the candidate ESP32-S3 application through the real S3 ROM and the
# Moon Lamp S3 second-stage bootloader in Espressif's chip emulator.
set -eu

ROOT="$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)"
cd "$ROOT"

PROFILE="${S3_BOARD_PROFILE:-tools/ota/testdata/esp32s3-test-profile.json}"
FIXTURE_DIR="${S3_FIXTURE_DIR:-}"
PACKAGE_DIR="${S3_PACKAGE_DIR:-}"
BOOTLOADER="${S3_BOOTLOADER:-bootloader/bootloader-esp32s3.bin}"
OUT_DIR="${S3_EMULATOR_OUT_DIR:-build/esp32s3-emulator}"
ESPTOOL="${ESPTOOL:-esptool}"
ESP_EMU="${ESP_EMU:-esp-emu}"
MARKER="ESP32-S3 TinyGo application reached main"

if [ ! -f "$PROFILE" ]; then
    echo "ESP32-S3 board profile not found: $PROFILE" >&2
    exit 1
fi
if [ -z "$FIXTURE_DIR" ] || [ -z "$PACKAGE_DIR" ]; then
    echo "Set S3_FIXTURE_DIR and S3_PACKAGE_DIR to the S3 TinyGo fixture and packaged slot images." >&2
    exit 1
fi
for file in "$FIXTURE_DIR/fixture.elf" "$FIXTURE_DIR/fixture.bin" \
    "$PACKAGE_DIR/app-a.bin" "$BOOTLOADER"; do
    if [ ! -s "$file" ]; then
        echo "Required ESP32-S3 emulator input is missing: $file" >&2
        exit 1
    fi
done

mkdir -p "$OUT_DIR"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT HUP INT TERM

go run ./tools/board generate \
    -profile "$PROFILE" \
    -go-out "$tmp/board_profile_esp32s3.go" \
    -c-out "$tmp/board_profile_esp32s3.h" \
    -sh-out "$tmp/flash-layout-esp32s3.env"
set -a
. "$tmp/flash-layout-esp32s3.env"
set +a

# The S3 test profile reserves two sectors for the redundant boot-state
# records. Start with erased sectors and an otherwise blank eFuse image:
# package/revision 0 identifies the base ESP32-S3 silicon variant.
head -c "$((FLASH_SECTOR_SIZE_BYTES * 2))" /dev/zero | tr '\000' '\377' > "$tmp/blank-state.bin"
head -c 336 /dev/zero > "$tmp/blank-efuse.bin"

FLASH_IMAGE="$OUT_DIR/esp32s3-emulator-flash.bin"
"$ESPTOOL" --chip esp32s3 merge-bin \
    --pad-to-size "$ESPTOOL_FLASH_SIZE" \
    --output "$FLASH_IMAGE" \
    "$BOOTLOADER_OFFSET" "$BOOTLOADER" \
    "$BOOT_STATE_OFFSET" "$tmp/blank-state.bin" \
    "$SLOT_A_OFFSET" "$PACKAGE_DIR/app-a.bin"

LOG="$OUT_DIR/esp32s3-emulator.log"
set +e
# esp-emu v1.6.0 models ESP32-S3 flash up to 8 MiB. The 16 MiB candidate
# N16R8 profile is still used for layout generation, but emulator identity
# checks assert the 8 MiB capacity exposed by its ROM model. This does not
# validate the physical module's 16 MiB flash capacity.
"$ESP_EMU" --chip esp32s3 --psram-size 8M --console usb-jtag \
    --firmware "$FLASH_IMAGE" \
    --efuse "$tmp/blank-efuse.bin" \
    --elf "$FIXTURE_DIR/fixture.elf" \
    --exit-on "$MARKER" --timeout 30s > "$LOG" 2>&1
STATUS=$?
set -e

cat "$LOG"
if [ "$STATUS" -ne 0 ]; then
    echo "ESP32-S3 emulator exited with status $STATUS" >&2
    exit "$STATUS"
fi
if ! grep -Fq "$MARKER" "$LOG"; then
    echo "ESP32-S3 did not reach TinyGo main(); expected the '$MARKER' marker." >&2
    exit 1
fi

echo "ESP32-S3 emulation passed: S3 ROM -> Moon Lamp bootloader -> TinyGo startup -> main()."
