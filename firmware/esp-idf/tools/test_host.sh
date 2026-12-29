#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "\${BASH_SOURCE[0]}")/.." && pwd)"
COMPONENT="$ROOT/components/product_config"
BUILD_DIR="$(mktemp -d)"
trap 'rm -rf "$BUILD_DIR"' EXIT
CC="\${CC:-cc}"
"$CC" -std=c11 -Wall -Wextra -Werror -pedantic \
  -fsanitize=address,undefined -fno-omit-frame-pointer \
  -I"$COMPONENT/include" \
  "$COMPONENT/moonlamp_wifi_credential_record.c" \
  "$COMPONENT/tests/test_wifi_credential_record.c" \
  -o "$BUILD_DIR/test_wifi_credential_record"
"$BUILD_DIR/test_wifi_credential_record"
