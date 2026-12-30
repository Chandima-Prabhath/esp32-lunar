#!/usr/bin/env bash
set -euo pipefail

REPO="Chandima-Prabhath/esp32-lunar"
BRANCH="esp-idf/rebuild"
WORKFLOW="esp-idf-firmware.yml"
ARTIFACT_NAME="esp-idf-classic-esp32"
API="https://api.github.com/repos/$REPO"

if [[ "$(uname -s)" != "Linux" || "$(uname -m)" != "x86_64" ]]; then
  echo "This one-command flasher currently supports Linux x86_64 only." >&2
  exit 1
fi

for command in curl python3 sha256sum unzip; do
  if ! command -v "$command" >/dev/null 2>&1; then
    echo "Required system command '$command' is missing." >&2
    exit 1
  fi
done

if [[ $# -gt 1 ]]; then
  echo "Usage: flash-latest-linux.sh [serial-port]" >&2
  exit 2
fi

PORT="${1:-/dev/ttyUSB0}"
TMP="$(mktemp -d)"
cleanup() { rm -rf "$TMP"; }
trap cleanup EXIT

echo "Looking up the latest successful native ESP-IDF build..."
python3 - "$API" "$BRANCH" "$WORKFLOW" "$ARTIFACT_NAME" > "$TMP/build-info" <<'PY'
import json
import sys
import urllib.error
import urllib.request
from urllib.parse import urlencode

api, branch, workflow, artifact_name = sys.argv[1:]

def get_json(url):
    request = urllib.request.Request(
        url,
        headers={
            "Accept": "application/vnd.github+json",
            "X-GitHub-Api-Version": "2022-11-28",
            "User-Agent": "esp32-lunar-one-shot-flasher",
            "Cache-Control": "no-cache",
        },
    )
    with urllib.request.urlopen(request, timeout=30) as response:
        return json.load(response)

try:
    query = urlencode({"branch": branch, "status": "completed", "per_page": 100})
    runs_url = f"{api}/actions/workflows/{workflow}/runs?{query}"
    runs = get_json(runs_url).get("workflow_runs", [])
    # GitHub's list endpoint is not guaranteed to return the newest run first.
    # Filter completed successful runs on the exact branch and sort explicitly.
    candidates = sorted(
        (
            run for run in runs
            if run.get("head_branch") == branch
            and run.get("status") == "completed"
            and run.get("conclusion") == "success"
        ),
        key=lambda run: (run.get("run_number", 0), run.get("created_at", "")),
        reverse=True,
    )
    for run in candidates:
        artifacts_url = f"{api}/actions/runs/{run['id']}/artifacts?per_page=100"
        artifacts = get_json(artifacts_url).get("artifacts", [])
        match = next(
            (
                artifact for artifact in artifacts
                if artifact.get("name") == artifact_name
                and not artifact.get("expired", False)
            ),
            None,
        )
        if match:
            print(run["id"])
            print(match["id"])
            print(run["head_sha"])
            print(run["run_number"], file=sys.stderr)
            break
    else:
        raise RuntimeError("No successful build with a non-expired flash package was found.")
except (urllib.error.URLError, urllib.error.HTTPError, KeyError, ValueError, RuntimeError) as error:
    print(f"Unable to locate the latest ESP-IDF flash package: {error}", file=sys.stderr)
    sys.exit(1)
PY

mapfile -t BUILD_INFO < "$TMP/build-info"
if [[ "${#BUILD_INFO[@]}" -ne 3 ]]; then
  echo "GitHub returned incomplete build metadata." >&2
  exit 1
fi
RUN_ID="${BUILD_INFO[0]}"
ARTIFACT_ID="${BUILD_INFO[1]}"
BUILD_SHA="${BUILD_INFO[2]}"

echo "Selected CI run $RUN_ID ($BUILD_SHA)"
echo "Downloading the private GitHub Actions artifact using authenticated access..."
mkdir -p "$TMP/package"

if command -v gh >/dev/null 2>&1 && gh auth status --hostname github.com >/dev/null 2>&1; then
  gh run download "$RUN_ID" --repo "$REPO" --name "$ARTIFACT_NAME" --dir "$TMP/package"
elif [[ -n "${GH_TOKEN:-}${GITHUB_TOKEN:-}" ]]; then
  AUTH_TOKEN="${GH_TOKEN:-$GITHUB_TOKEN}"
  curl --fail --silent --show-error --location \
    -H "Accept: application/vnd.github+json" \
    -H "Authorization: Bearer $AUTH_TOKEN" \
    "$API/actions/artifacts/$ARTIFACT_ID/zip" \
    --output "$TMP/flash-package.zip"
  unzip -q "$TMP/flash-package.zip" -d "$TMP/package"
else
  cat >&2 <<'EOF'
This repository's Actions artifacts require GitHub authentication.
Authenticate GitHub CLI first:
  gh auth login
or export a token with Actions read access:
  export GH_TOKEN=...
Then rerun the same one-shot command.
EOF
  exit 1
fi

cd "$TMP/package"

for file in bootloader.bin partition-table.bin ota_data_initial.bin esp32_lunar.bin BUILD_INFO SHA256SUMS; do
  if [[ ! -s "$file" ]]; then
    echo "Flash package is missing '$file'." >&2
    exit 1
  fi
done
sha256sum --check SHA256SUMS
grep -Fx 'target=esp32' BUILD_INFO
grep -Fx 'flash_size=4MB' BUILD_INFO
grep -Fx 'efuses=not_touched' BUILD_INFO
grep -Fx 'nvs_partitions=not_written' BUILD_INFO

echo
echo "Installing the pinned Espressif flashing utility into a temporary directory..."
python3 -m pip install --disable-pip-version-check --quiet \
  --target "$TMP/python" "esptool==5.1.0"
export PYTHONPATH="$TMP/python${PYTHONPATH:+:$PYTHONPATH}"
python3 -m esptool version

echo
echo "Checking the connected chip and its physical flash capacity..."
FLASH_INFO="$(python3 -m esptool --chip esp32 --port "$PORT" --baud 115200 flash-id 2>&1)" || {
  printf '%s\n' "$FLASH_INFO" >&2
  exit 1
}
printf '%s\n' "$FLASH_INFO"
if ! grep -Eiq 'Detected flash size:[[:space:]]*4MB' <<< "$FLASH_INFO"; then
  echo "Refusing to flash: the board did not report exactly 4 MB of flash." >&2
  exit 1
fi

echo
echo "Flashing classic ESP32 development firmware to $PORT..."
echo "Writing bootloader, partition table, OTA selection metadata and OTA slot A."
echo "NVS partitions are not written; no full-chip erase or eFuse operation is performed."
python3 -m esptool \
  --chip esp32 --port "$PORT" --baud 460800 \
  write-flash --flash-mode dio --flash-freq 40m --flash-size 4MB \
  0x1000 bootloader.bin \
  0x10000 partition-table.bin \
  0x17000 ota_data_initial.bin \
  0x20000 esp32_lunar.bin

echo
echo "Flash completed."
if [[ -t 0 && -t 1 ]]; then
  echo "Opening the 115200-baud serial monitor. Press Ctrl+] to exit."
  python3 -m serial.tools.miniterm "$PORT" 115200 --raw
else
  echo "Skipping the interactive serial monitor because stdin/stdout is not a TTY."
  echo "To view the board output, open a terminal and run:"
  printf '  python3 -m serial.tools.miniterm %q 115200 --raw\n' "$PORT"
fi
