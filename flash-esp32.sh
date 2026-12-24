#!/bin/bash

# Add the official TinyGo to the front of the PATH
export PATH="$HOME/.local/tinygo/bin:$PATH"

TARGET_PORT="${1:-/dev/ttyUSB0}"

# TinyGo 0.45.0 requires a specific board target. 
# 'esp32-coreboard-v2' is the standard for generic ESP32 dev boards.
TARGET_BOARD="esp32-coreboard-v2"

echo "🔧 Using Go: $(go version)"
echo "🔧 Using TinyGo: $(tinygo version)"
echo "🚀 Flashing to $TARGET_BOARD on $TARGET_PORT..."

tinygo flash -target="$TARGET_BOARD" -port="$TARGET_PORT" ./main.go

if [ $? -eq 0 ]; then
    echo ""
    echo "✅ Flash successful!"
    echo "You can now run: tinygo monitor -port=$TARGET_PORT"
else
    echo "❌ Flash failed."
    echo "💡 Tip: Run 'tinygo targets | grep esp32' to see other available board targets."
fi