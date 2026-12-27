#!/usr/bin/env bash
set -Eeuo pipefail

readonly PACKAGE_ARCHIVE_URL="https://codeload.github.com/Chandima-Prabhath/esp32-lunar/tar.gz/refs/heads/rust-esp32-artifacts"

if [[ "$(uname -s)" != "Linux" || "$(uname -m)" != "x86_64" ]]; then
  echo "The bundled ESP32 flasher currently supports Linux x86_64 only." >&2
  exit 1
fi

if [[ "$#" -gt 1 ]]; then
  echo "Usage: flash-latest.sh [serial-port]" >&2
  echo "Example: curl -fsSL https://raw.githubusercontent.com/Chandima-Prabhath/esp32-lunar/experimental/firmware/rust/flash-latest.sh | bash -s -- /dev/ttyUSB0" >&2
  exit 2
fi

for command in curl tar sha256sum find mktemp; do
  if ! command -v "$command" >/dev/null 2>&1; then
    echo "Required command '$command' was not found. Install it and retry." >&2
    exit 1
  fi
done

tmp_dir="$(mktemp -d)"
cleanup() {
  rm -rf "$tmp_dir"
}
trap cleanup EXIT

archive="$tmp_dir/esp32-lunar-development.tar.gz"
unpack_dir="$tmp_dir/unpacked"
mkdir -p "$unpack_dir"

echo "Downloading the latest validated ESP32 development package..."
curl --fail --location --silent --show-error \
  --retry 3 --retry-delay 1 --connect-timeout 20 --max-time 600 \
  "$PACKAGE_ARCHIVE_URL" --output "$archive"

tar -xzf "$archive" -C "$unpack_dir"

mapfile -t images < <(find "$unpack_dir" -type f -name "lunar-rust-esp32.elf" -print)
if [[ "${#images[@]}" -ne 1 ]]; then
  echo "Expected exactly one published ESP32 firmware image; found ${#images[@]}." >&2
  exit 1
fi

package_dir="$(dirname "${images[0]}")"
if [[ ! -f "$package_dir/flash-linux.sh" || ! -f "$package_dir/SHA256SUMS" ]]; then
  echo "The downloaded development package is incomplete." >&2
  exit 1
fi

echo "Verifying firmware package checksums..."
(
  cd "$package_dir"
  sha256sum --check --status SHA256SUMS || {
    echo "Package checksum verification failed; refusing to flash." >&2
    exit 1
  }
)

chmod +x "$package_dir/flash-linux.sh" "$package_dir/tools/espflash"
echo "Package verified. Starting ESP32 flashing..."
"$package_dir/flash-linux.sh" "$@"
