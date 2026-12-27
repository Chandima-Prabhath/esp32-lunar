#!/usr/bin/env bash
set -euo pipefail

REPO="Chandima-Prabhath/esp32-lunar"
BRANCH="experiment/rust-esp32"
ARTIFACT_BRANCH="rust-esp32-artifacts"
WORKFLOW="rust-experiment.yml"

if [[ "$(uname -s)" != "Linux" || "$(uname -m)" != "x86_64" ]]; then
  echo "This one-command flasher currently supports Linux x86_64 only." >&2
  exit 1
fi

for command in curl sed head mktemp sha256sum; do
  if ! command -v "$command" >/dev/null 2>&1; then
    echo "Required system command '$command' is missing." >&2
    exit 1
  fi
done

API="https://api.github.com/repos/$REPO"
RAW="https://raw.githubusercontent.com/$REPO/$ARTIFACT_BRANCH"
TMP="$(mktemp -d)"
cleanup() { rm -rf "$TMP"; }
trap cleanup EXIT

echo "Looking up the latest successful ESP32 Rust build..."
RUNS_JSON="$TMP/runs.json"
curl --fail --silent --show-error --location \
  -H "Accept: application/vnd.github+json" \
  "$API/actions/workflows/$WORKFLOW/runs?branch=$BRANCH&status=success&per_page=1" \
  --output "$RUNS_JSON"

RUN_ID="$(sed -n 's/^[[:space:]]*"id":[[:space:]]*\([0-9][0-9]*\),/\1/p' "$RUNS_JSON" | head -n 1)"
BUILD_SHA="$(sed -n 's/^[[:space:]]*"head_sha":[[:space:]]*"\([0-9a-f][0-9a-f]*\)".*/\1/p' "$RUNS_JSON" | head -n 1)"
if [[ -z "$RUN_ID" || -z "$BUILD_SHA" ]]; then
  echo "No successful firmware build was found for $BRANCH." >&2
  exit 1
fi

echo "Found successful CI run: $RUN_ID ($BUILD_SHA)"
PACKAGE="$TMP/package"
mkdir -p "$PACKAGE/tools"

echo "Downloading firmware, the 40 MHz bootloader, and the flasher..."
for file in lunar-rust-esp32.elf bootloader.bin espflash.toml partitions.csv SHA256SUMS; do
  curl --fail --silent --show-error --location \
    "$RAW/builds/$BUILD_SHA/$file" --output "$PACKAGE/$file"
done
curl --fail --silent --show-error --location \
  "$RAW/builds/$BUILD_SHA/tools/espflash" --output "$PACKAGE/tools/espflash"
chmod +x "$PACKAGE/tools/espflash"

cd "$PACKAGE"
sha256sum --check SHA256SUMS

echo
echo "Ready to flash the latest successful classic ESP32 experimental image."
echo "The package uses the board's confirmed 40 MHz crystal bootloader."
echo "Connect your ESP32 using a USB data cable."
echo

if [[ $# -gt 1 ]]; then
  echo "Usage: flash-latest-linux.sh [serial-port]" >&2
  exit 2
fi

if [[ ! -r /dev/tty ]]; then
  echo "An interactive terminal is required for runtime Wi-Fi provisioning." >&2
  exit 1
fi

set +e
if [[ $# -eq 1 ]]; then
  ./tools/espflash --skip-update-check flash --chip esp32 --port "$1" --monitor ./lunar-rust-esp32.elf </dev/tty
else
  ./tools/espflash --skip-update-check flash --chip esp32 --monitor ./lunar-rust-esp32.elf </dev/tty
fi
status=$?
set -e
exit "$status"
