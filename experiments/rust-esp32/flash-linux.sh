#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
FLASHER="$SCRIPT_DIR/tools/espflash"
IMAGE="$SCRIPT_DIR/lunar-rust-esp32.elf"

if [[ ! -x "$FLASHER" ]]; then
  echo "Bundled espflash executable is missing or not executable." >&2
  exit 1
fi

if [[ ! -f "$IMAGE" ]]; then
  echo "Firmware ELF is missing: $IMAGE" >&2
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

if [[ $# -eq 1 ]]; then
  PORT="$1"
  exec "$FLASHER" --skip-update-check flash --chip esp32 --port "$PORT" --monitor "$IMAGE"
else
  exec "$FLASHER" --skip-update-check flash --chip esp32 --monitor "$IMAGE"
fi
