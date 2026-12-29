#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
FLASHER="$SCRIPT_DIR/tools/espflash"
IMAGE="$SCRIPT_DIR/lunar-rust-esp32.elf"

if [[ ! -x "$FLASHER" ]]; then
  echo "Bundled espflash executable is missing or not executable." >&2
  exit 1
fi

if [[ ! -f "$IMAGE" || ! -f "$SCRIPT_DIR/bootloader.bin" || ! -f "$SCRIPT_DIR/espflash.toml" ]]; then
  echo "Firmware package is incomplete (ELF, 40 MHz bootloader, or espflash.toml missing)." >&2
  exit 1
fi

if [[ "$(uname -s)" != "Linux" || "$(uname -m)" != "x86_64" ]]; then
  echo "This portable package currently supports Linux x86_64 only." >&2
  exit 1
fi

if [[ $# -gt 1 ]]; then
  echo "Usage: $0 [serial-port]" >&2
  exit 2
fi

(
  cd "$SCRIPT_DIR"
  if [[ ! -f SHA256SUMS ]]; then
    echo "Firmware package checksum manifest is missing." >&2
    exit 1
  fi
  sha256sum --check SHA256SUMS
)
cd "$SCRIPT_DIR"
set +e
if [[ $# -eq 1 ]]; then
  "$FLASHER" --skip-update-check flash --chip esp32 --port "$1" --baud 921600 --monitor "$IMAGE"
else
  "$FLASHER" --skip-update-check flash --chip esp32 --baud 921600 --monitor "$IMAGE"
fi
status=$?
set -e
exit "$status"
