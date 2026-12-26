ESP32 Lunar Rust experiment — classic ESP32

Requirements:
  - Linux x86_64
  - USB data cable connected to the classic ESP32 board
  - Access to the serial device (usually /dev/ttyUSB0 or /dev/ttyACM0)

Flash:
  1. Extract this package.
  2. Open a terminal in the extracted directory.
  3. Run: ./flash-linux.sh
     Or specify the port: ./flash-linux.sh /dev/ttyUSB0

The package includes a prebuilt espflash executable and an ESP-IDF
second-stage bootloader configured for the prototype's confirmed
40 MHz crystal. You do not need Rust, Cargo, Python, esptool, or an
internet connection to flash.

This is an experimental Stage 7 image, not production firmware.
On first boot it prompts for Wi-Fi credentials over the interactive serial monitor and saves them in the reserved configuration sector; subsequent boots reconnect automatically. Credentials are stored in plain flash on this development prototype, are never logged, and are not exposed through HTTP. A power interruption during a settings save may require first-time setup again.
It then
connects in station mode, obtains IPv4 configuration through DHCP,
and serves the local Moon Lamp browser control application over HTTP.
The app supports power, brightness, and steady/breathing/pulse scenes;
output is simulated because the LED driver is not finalized. Credentials
are not embedded in the firmware image. OTA and physical LED control are not
implemented. Classic ESP32 only.

Verify the package with:
  sha256sum --check SHA256SUMS
