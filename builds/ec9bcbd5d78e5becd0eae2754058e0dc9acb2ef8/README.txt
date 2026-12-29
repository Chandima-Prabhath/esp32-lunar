ESP32 Lunar Rust firmware — classic ESP32

Requirements: Linux x86_64, USB data cable and serial-device access.

Flash with ./flash-linux.sh, or specify a port:
  ./flash-linux.sh /dev/ttyUSB0

This package includes prebuilt espflash and an ESP-IDF second-stage
bootloader with application rollback enabled. No Rust, Cargo, Python,
esptool, package manager or internet connection is required to flash.

Development validation image only; not a production/client release.
On first boot, the device opens a temporary WPA2 setup network named
MoonLamp-Setup-xxxxxx (suffix derived from the device MAC). Join it
with the shared setup password: moonlamp-setup. The captive portal
collects Wi-Fi credentials; credentials are saved only after the
station connects successfully. The setup access point then shuts down.
The local control dashboard is available on the customer's Wi-Fi.
Power, brightness and steady/breathing/pulse scenes are supported;
LED output remains simulated until the physical driver is finalized.
After Wi-Fi connects, hold BOOT (GPIO0) for 3 seconds to request a
development OTA from GitHub Releases. HTTPS uses TLS 1.3 without
server-certificate verification; the Ed25519 manifest signature and
image digest remain mandatory. A successful update is staged for the
next power cycle. Production OTA remains blocked until board revision
identity is verified.

Verify integrity with: sha256sum --check SHA256SUMS
