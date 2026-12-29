# Native ESP-IDF firmware foundation

This is the clean native ESP-IDF application for the Moon Lamp product.

## Toolchain

- ESP-IDF: v6.1.1
- Target: classic ESP32
- Language: C
- CI image: official `espressif/idf:v6.1.1` container

Build from this directory in an activated ESP-IDF environment:

```sh
idf.py build
idf.py size
```

## One-shot development flasher

On Linux x86_64, the latest successful CI build can be downloaded, checksum-verified, flashed and monitored with one command:

```sh
curl -fsSL https://raw.githubusercontent.com/Chandima-Prabhath/esp32-lunar/esp-idf/rebuild/firmware/esp-idf/tools/flash-latest-linux.sh | bash
```

The script requires an authenticated GitHub CLI session (`gh auth login`) or a `GH_TOKEN`/`GITHUB_TOKEN` with permission to read Actions artifacts, because GitHub requires authentication to download this repository's build artifacts. The default serial port is `/dev/ttyUSB0`. Pass another port as the script argument when needed:

```sh
curl -fsSL https://raw.githubusercontent.com/Chandima-Prabhath/esp32-lunar/esp-idf/rebuild/firmware/esp-idf/tools/flash-latest-linux.sh | bash -s -- /dev/ttyUSB1
```

The script checks that the target is a classic ESP32 with exactly 4 MiB flash before writing. It writes the bootloader, partition table, initial OTA selection metadata (selecting OTA slot A), and application at their configured offsets. It does not write either NVS partition, issue a full-chip erase, or read/modify eFuses. It installs the pinned `esptool` into a temporary directory and removes the downloaded package when the monitor exits. Use a data-capable USB cable and ensure the current user has permission to access the serial port. When run from an interactive terminal, the script opens the serial monitor; press `Ctrl+]` to exit. When piped into `bash` without an interactive terminal, it skips the monitor and prints the command to open it separately.

**Important:** This is a development flasher for the prototype layout. Updating the partition table and OTA selection metadata changes how existing flash regions are interpreted. It does not erase NVS bytes, but old firmware data may not be compatible with this layout. Keep a recovery path available. This build does not provide a credential-entry portal; without a valid credential record in the new `nvs_product` partition, Wi-Fi remains stopped. The command does not seed Wi-Fi credentials.

## Development Wi-Fi credential provisioning

The prototype has no customer setup portal yet. Provision test Wi-Fi credentials from ordinary Linux with Python and `esptool`; **ESP-IDF does not need to be installed or activated**:

```sh
python3 firmware/esp-idf/tools/provision-wifi-linux.py --port /dev/ttyUSB0
```

The utility prompts for the SSID and reads the password without echoing it. It installs pinned versions of Espressif's standalone NVS partition generator and `esptool` into a temporary directory, generates the existing versioned `MLWC` credential blob under namespace `product`, key `wifi_v1`, and removes the temporary packages when finished. No ESP-IDF toolchain or preinstalled `esptool` is required, and the host Python environment is not modified. It requires Python 3, pip, network access for the temporary package downloads, and serial-port access. Before writing, it checks the connected board reports exactly 4 MiB flash and requires the operator to type `WRITE`.

**This operation replaces only the dedicated `nvs_product` partition** at offset `0x379000` (32 KiB). It does not touch the bootloader, partition table, OTA metadata, system NVS, eFuses or any other partition. It is a development utility, not customer provisioning or a secure manufacturing process. The partition is currently unencrypted; physical flash access can expose credentials. Use only disposable test credentials on a network you control.

After successful provisioning, reset the board. The firmware should load the record and start station-only connectivity. Do not run the utility unless you intend to overwrite the existing `nvs_product` contents.

## Current scope

The application currently:

- reports application/framework version, chip identity, reset reason and physical flash capacity;
- initializes the dedicated `nvs_product` partition without automatic erase;
- loads the bounded, versioned Wi-Fi credential record and never logs credential contents;
- starts native ESP-IDF station-only Wi-Fi when saved credentials exist;
- exposes a read-only connectivity state snapshot: stopped, connecting, online or reconnecting;
- considers the station online only after IPv4 acquisition, not merely Wi-Fi association;
- reconnects after station disconnect with exponential backoff capped at 30 seconds;
- keeps Wi-Fi driver credential storage in RAM so product NVS remains the authoritative copy.

It does not yet implement customer provisioning, a recovery input, local control, mDNS, OTA transport, production security or lamp output. The station-only hardware test sequence and safety constraints are documented in [the connectivity hardware qualification plan](../../docs/CONNECTIVITY_HARDWARE_QUALIFICATION.md). If no valid credentials exist, networking remains stopped; no setup AP is started. The recovery input is intentionally not assigned until the production board interface is selected.

## Persistence and security

The `nvs_product` partition is separate from framework NVS. The credential record is a bounded binary format stored as one NVS blob. NVS initialization/corruption errors are reported without automatically erasing data.

This development build uses unencrypted NVS. Credentials are plaintext in flash and are not protected against physical flash access. No Secure Boot, Flash Encryption, NVS encryption, production key provisioning or eFuse operation is enabled.

## Partition layout

The 4 MiB prototype configuration uses two 1700 KiB OTA app slots, an 8 KiB `otadata` partition, 24 KiB system NVS, 32 KiB product NVS, a reserved 4 KiB `nvs_keys` partition and unallocated flash reserve. CI decodes and validates the generated partition table and checks app/bootloader size budgets.

This is a development capacity candidate, not a production-qualified partition table. App growth, NVS encryption/key storage, Secure Boot V2 bootloader size, recovery and manufacturing requirements still need validation. The `nvs_keys` partition is reserved only; it does not provide confidentiality in this build.
