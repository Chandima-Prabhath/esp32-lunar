#!/bin/sh
# Builds the firmware. Usage: ./build.sh [version]
set -e
version="${1:-1}"
: "${TINYGO_TARGET:?source the selected board flash-layout.env first}"
mkdir -p build
for ext in elf bin; do
    tinygo build -target="$TINYGO_TARGET" -stack-size=16kb \
        -ldflags="-X main.version=$version" -o "build/app.$ext" .
done
