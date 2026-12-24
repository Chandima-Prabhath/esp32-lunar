#!/bin/bash
set -e

echo "🚀 Starting TinyGo Automated Setup..."

# 1. Detect Architecture
ARCH=$(uname -m)
if [ "$ARCH" = "x86_64" ]; then
    TG_ARCH="amd64"
elif [ "$ARCH" = "aarch64" ] || [ "$ARCH" = "arm64" ]; then
    TG_ARCH="arm64"
else
    echo "❌ Unsupported architecture: $ARCH"
    exit 1
fi

# 2. Remove old conflicting installations
echo "🧹 Cleaning up old TinyGo installations..."
if command -v dnf &> /dev/null; then
    sudo dnf remove -y tinygo 2>/dev/null || true
elif command -v apt &> /dev/null; then
    sudo apt remove -y tinygo 2>/dev/null || true
fi
sudo snap remove tinygo 2>/dev/null || true

# 3. Fetch the latest official release URL dynamically
echo "🔍 Finding the latest TinyGo release for linux-${TG_ARCH}..."
TINYGO_URL=$(curl -s https://api.github.com/repos/tinygo-org/tinygo/releases/latest | grep -o "https://[^\" ]*linux-${TG_ARCH}\.tar\.gz" | tr -d '[:space:]' | head -n 1)

if [ -z "$TINYGO_URL" ]; then
    echo "❌ Could not find a release URL. Check your internet connection."
    exit 1
fi

# 4. Download and Extract
echo "📦 Downloading TinyGo from: $TINYGO_URL"
curl -sL -o ~/tinygo-latest.tar.gz "$TINYGO_URL"

if ! file ~/tinygo-latest.tar.gz | grep -q "gzip compressed"; then
    echo "❌ Downloaded file is not a valid archive."
    rm -f ~/tinygo-latest.tar.gz
    exit 1
fi

echo "📂 Installing to ~/.local/tinygo..."
mkdir -p ~/.local
rm -rf ~/.local/tinygo
tar -C ~/.local -xzf ~/tinygo-latest.tar.gz
rm -f ~/tinygo-latest.tar.gz

# 5. Update Shell Profile (Bash or Zsh)
SHELL_RC="$HOME/.bashrc"
if [ "$SHELL" = "/bin/zsh" ] || [ -n "$ZSH_VERSION" ]; then
    SHELL_RC="$HOME/.zshrc"
fi

if ! grep -q "\$HOME/.local/tinygo/bin" "$SHELL_RC"; then
    echo "🔧 Adding TinyGo to your PATH in $SHELL_RC..."
    echo 'export PATH="$HOME/.local/tinygo/bin:$PATH"' >> "$SHELL_RC"
fi

# 6. Fix Serial Port Permissions (Fedora/Ubuntu)
echo "🔌 Ensuring serial port permissions..."
if id -nG "$USER" | grep -qw "dialout"; then
    echo "✅ User is already in the 'dialout' group."
else
    echo "⚠️ Adding user to 'dialout' group for serial port access..."
    sudo usermod -aG dialout "$USER"
    echo "💡 NOTE: You may need to log out and log back in (or reboot) for group changes to take effect."
fi

# 7. Final Verification
export PATH="$HOME/.local/tinygo/bin:$PATH"
echo ""
echo "✅ Setup Complete!"
echo "TinyGo version: $(tinygo version)"
echo ""
echo "🎉 You are ready to flash! Run 'source $SHELL_RC' or restart your terminal to apply PATH changes."