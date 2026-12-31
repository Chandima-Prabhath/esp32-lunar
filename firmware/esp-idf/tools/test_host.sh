#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BUILD_DIR="$(mktemp -d)"
trap 'rm -rf "$BUILD_DIR"' EXIT
CC="${CC:-cc}"
COMMON_FLAGS=(-std=c11 -Wall -Wextra -Werror -pedantic
  -fsanitize=address,undefined -fno-omit-frame-pointer)

"$CC" "${COMMON_FLAGS[@]}" \
  -I"$ROOT/components/product_config/include" \
  "$ROOT/components/product_config/moonlamp_wifi_credential_record.c" \
  "$ROOT/components/product_config/tests/test_wifi_credential_record.c" \
  -o "$BUILD_DIR/test_wifi_credential_record"
"$BUILD_DIR/test_wifi_credential_record"

"$CC" "${COMMON_FLAGS[@]}" \
  -I"$ROOT/components/connectivity/include" \
  "$ROOT/components/connectivity/moonlamp_reconnect_policy.c" \
  "$ROOT/components/connectivity/tests/test_reconnect_policy.c" \
  -o "$BUILD_DIR/test_reconnect_policy"
"$BUILD_DIR/test_reconnect_policy"

"$CC" "${COMMON_FLAGS[@]}" \
  -I"$ROOT/components/ota/include" \
  "$ROOT/components/ota/moonlamp_ota_manifest.c" \
  "$ROOT/components/ota/tests/test_manifest.c" \
  -o "$BUILD_DIR/test_ota_manifest"
"$BUILD_DIR/test_ota_manifest"
