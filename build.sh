#!/bin/sh
# Builds the firmware. Usage: ./build.sh [version]
set -e
version="${1:-1}"
mkdir -p build
for ext in elf bin; do
    tinygo build -target=esp32-coreboard-v2 -stack-size=16kb \
        -ldflags="-X main.version=$version" -o "build/app.$ext" .
done
