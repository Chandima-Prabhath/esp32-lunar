#!/bin/sh
# Builds firmware for the selected board profile.
# Source its flash-layout.env before running; only implemented platforms are accepted.
set -e
version="${1:-1}"
: "${MCU_PLATFORM:?source the selected board flash-layout.env first}"
: "${TINYGO_TARGET:?source the selected board flash-layout.env first}"
case "$MCU_PLATFORM" in
    esp32|esp32s3) ;;
    *)
        echo "MCU platform $MCU_PLATFORM is not implemented by this build script yet" >&2
        exit 1
        ;;
esac
output_dir="${BUILD_OUTPUT_DIR:-build}"
mkdir -p "$output_dir"
for ext in elf bin; do
    tinygo build -target="$TINYGO_TARGET" -tags=noslog -stack-size=16kb \
        -ldflags="-X main.version=$version" -o "$output_dir/app.$ext" .
done
