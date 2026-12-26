#!/usr/bin/env bash
set -euo pipefail

REPO="Chandima-Prabhath/esp32-lunar"
BRANCH="experiment/rust-esp32"
WORKFLOW="rust-experiment.yml"

if [[ "$(uname -s)" != "Linux" || "$(uname -m)" != "x86_64" ]]; then
  echo "This one-command flasher currently supports Linux x86_64 only." >&2
  exit 1
fi

for command in curl unzip sed; do
  if ! command -v "$command" >/dev/null 2>&1; then
    echo "Required system command '$command' is missing." >&2
    exit 1
  fi
done

if ! command -v sha256sum >/dev/null 2>&1; then
  echo "Required system command 'sha256sum' is missing." >&2
  exit 1
fi

API="https://api.github.com/repos/$REPO"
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
if [[ -z "$RUN_ID" ]]; then
  echo "No successful firmware build was found for $BRANCH." >&2
  exit 1
fi

echo "Found successful CI run: $RUN_ID"
ARTIFACTS_JSON="$TMP/artifacts.json"
curl --fail --silent --show-error --location \
  -H "Accept: application/vnd.github+json" \
  "$API/actions/runs/$RUN_ID/artifacts" \
  --output "$ARTIFACTS_JSON"

ARTIFACT_ID="$(sed -n 's/^[[:space:]]*"id":[[:space:]]*\([0-9][0-9]*\),/\1/p' "$ARTIFACTS_JSON" | head -n 1)"
if [[ -z "$ARTIFACT_ID" ]]; then
  echo "The successful CI run has no downloadable firmware artifact." >&2
  exit 1
fi

echo "Downloading CI firmware package..."
curl --fail --silent --show-error --location \
  -H "Accept: application/vnd.github+json" \
  "$API/actions/artifacts/$ARTIFACT_ID/zip" \
  --output "$TMP/firmware.zip"

unzip -q "$TMP/firmware.zip" -d "$TMP/package"
cd "$TMP/package"

if [[ ! -f "lunar-rust-esp32.elf" || ! -x "tools/espflash" || ! -f "SHA256SUMS" ]]; then
  echo "Downloaded artifact is incomplete; refusing to flash." >&2
  exit 1
fi

sha256sum --check SHA256SUMS

echo
echo "Ready to flash the latest successful classic ESP32 experimental image."
echo "Connect your ESP32 using a USB data cable."
echo "If automatic serial-port detection fails, rerun with a port, e.g.:"
echo "  curl -fsSL https://raw.githubusercontent.com/$REPO/$BRANCH/experiments/rust-esp32/flash-latest-linux.sh | bash -s -- /dev/ttyUSB0"
echo

if [[ $# -gt 1 ]]; then
  echo "Usage: flash-latest-linux.sh [serial-port]" >&2
  exit 2
fi

if [[ $# -eq 1 ]]; then
  exec ./tools/espflash --skip-update-check flash --chip esp32 --port "$1" --monitor ./lunar-rust-esp32.elf
else
  exec ./tools/espflash --skip-update-check flash --chip esp32 --monitor ./lunar-rust-esp32.elf
fi
