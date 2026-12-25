# esp32-lunar

TinyGo firmware and a custom A/B bootloader for the Moon Lamp ESP32 prototype.

## Release flow

```
dev branch  -> signed development prerelease -> /dev/latest/metadata.bin -> development devices
main branch -> signed stable release         -> /latest/metadata.bin     -> production devices
```

Development and stable releases have different signed channel identities and
different relay paths. A development image cannot be installed by a stable
device, and stable release publishing remains disabled until a verified
production board profile is configured.

The device checks for updates every five minutes. It validates signed metadata
and exact hardware compatibility before erasing the inactive slot, verifies
the downloaded bytes after writing them to flash, then reboots into the
candidate. If the candidate does not confirm itself, the bootloader rolls back.

## Requirements

- Go 1.26 or newer
- TinyGo 0.45.0
- esptool 5.5.0 (CLI and Python API; the USB flasher uses the pinned API)
- Xtensa ESP32 GCC toolchain (`xtensa-esp32-elf-gcc`) or Docker/Podman (the USB script falls back to the pinned ESP-IDF 5.5 image; Podman mounts use SELinux relabeling where supported)
- Node.js 22.19 or newer (for relay tests and deployment)
- A Cloudflare account for the public HTTP relay

The current development target is a classic ESP32-D0WD-V3 development board
with 4 MiB flash. Its board ID is `generic-esp32-devkit-30pin`; this is not a
production board identity.

## 1. OTA signing key

Skip key generation if `ota/pubkey.go` already contains the public key that
matches the GitHub Actions secret. Generating a new key invalidates all
firmware signed by the old key.

```sh
go run ./tools/ota keygen
gh secret set OTA_PRIVATE_KEY < ota_private_key.txt
```

Back up `ota_private_key.txt` securely and never commit it. Commit the
corresponding `ota/pubkey.go` public key.

Development releases are published as GitHub prereleases tagged
`dev-vN`. A mutable `dev-latest` release contains the current development
metadata pointer. Stable releases use version tags `vN` and are published
only from `main`.

## 2. Deploy the Cloudflare relay

The ESP32 prototype uses plain HTTP. The Cloudflare Worker downloads assets
from public GitHub Releases over HTTPS and streams them to the board. It has no
signing key; the device verifies the Ed25519 signature itself.

If this is a fork, change `REPO` at the top of `relay/worker.js`.

```sh
cd relay
npx wrangler login
npx wrangler deploy
```

Use the deployed `workers.dev` URL with `http://` from the firmware config.
The development device requests:

```text
http://YOUR-WORKER/dev/latest/metadata.bin
```

The stable feed is:

```text
http://YOUR-WORKER/latest/metadata.bin
```

Both metadata endpoints return exactly 268 bytes: an OTA v2 envelope, the
192-byte signed release descriptor, and a raw 64-byte Ed25519 signature.

Development firmware images are fetched from
`/dev-vN/app-a.bin` or `/dev-vN/app-b.bin`. Stable images are fetched from
`/vN/app-a.bin` or `/vN/app-b.bin`.

Check the development metadata endpoint:

```sh
curl -i http://YOUR-WORKER/dev/latest/metadata.bin
```

Expect `200 OK` and `Content-Length: 268`. A 404 usually means no development
release has been published yet, the repository is private, or the Worker
repository name is wrong.

Redeploy the Worker after changing `relay/worker.js`.

## 3. Flash the development board over USB

This is a full prototype cutover. It replaces the old prototype bootloader,
boot-state format, and application image. Do not attempt to use the old OTA
format to upgrade the prototype.

From the repository root:

```sh
esptool --port /dev/ttyUSB0 flash-id
./flash-esp32.sh /dev/ttyUSB0
```

The script:
1. Builds the TinyGo firmware.
2. Rebuilds the custom bootloader.
3. Packages development-channel OTA v2 images for USB (without emitting
   unsigned OTA metadata).
4. Initializes empty v2 boot-state sectors.
5. Flashes the bootloader, boot-state sectors, and slot A using one persistent
   ESP32 ROM-loader connection. It resets the board only after all writes and
   readback verification have completed.
6. Writes the application in 64 KiB sector-aligned chunks and verifies each
   chunk using esptool's flash MD5 operation. A failed chunk is retried after
   reconnecting; successful chunks do not trigger a USB reconnect or reset.
7. Saves a SHA-256-bound checkpoint after each verified chunk so an interrupted
   transfer can resume only when the image and slot still match.

The USB flasher defaults to 460800 baud, validated on the current generic
ESP32 development board. It can be overridden without editing the script:

```sh
FLASH_BAUD=230400 ./flash-esp32.sh /dev/ttyUSB0
```

The Python flasher intentionally uses the ROM download mode rather than the
esptool stub because the stub has not been reliable on this board. Install the
pinned host-side Python package with `python3 -m pip install esptool==5.5.0`
if the `esptool` CLI is available but the Python module is missing.

It does not use `tinygo flash`. Never run `tinygo flash` because that would
overwrite the custom bootloader.

The bootloader build requires the Xtensa ESP32 GCC toolchain. If your serial
port gives “permission denied” on Linux, add your user to the `dialout` group
and log in again. Some boards require holding BOOT while connecting.

## 4. Configure Wi-Fi

A board without saved settings opens its setup network:

1. Join `esp32-lunar-setup`, password `lunarsetup`.
2. Open `http://192.168.4.1` if the setup page does not appear automatically.
3. Enter the 2.4 GHz Wi-Fi name and password, then save and restart.

The settings are stored separately from firmware and survive OTA updates.

## 5. Verify development OTA

```sh
tinygo monitor -port=/dev/ttyUSB0
```

A normal development update should show the following stages:

```text
ota-boot: starting slot A
OTA: fetching OTA v2 metadata
OTA: verifying release signature
ota: installing OTA v2 version N (...) into slot b
ota: OTA v2 image installed and validated; restarting
ota-boot: starting slot B
ota: trying new firmware
ota: new firmware confirmed
```

The version number will be the GitHub Actions workflow run number. Pushes to
`dev` publish development prereleases. They do not update stable devices.

## 6. Enable stable releases only for production hardware

Stable publishing is deliberately gated. Do not enable it for the generic
development board.

After the production PCB, MCU, flash component, board revision, and bootloader
profile have been verified, add a canonical `firmware-profile.json` for that
exact board. Set its status to `verified` and its release channel to
`stable`, then generate and commit the matching application, bootloader, and USB
flash-layout files:

```sh
go run ./tools/board generate \
  -profile boards/YOUR-BOARD/firmware-profile.json
```

Configure these repository variables:

- `OTA_RELEASE_ENABLED=true`
- `OTA_RELEASE_PROFILE=boards/YOUR-BOARD/firmware-profile.json`

The existing `OTA_PRIVATE_KEY` Actions secret is also required. CI verifies
that the generated Go and C identities match the selected profile. Only the
protected `main` workflow can publish stable releases. The current generic
development profile cannot pass stable-profile validation.

## OTA v2 contract

- One exact 268-byte signed metadata object.
- A fixed 192-byte release descriptor identifying product, board, PCB revision
  range, MCU variant and silicon revision range, flash requirement, layout,
  bootloader ABI, channel, firmware version, image sizes, and SHA-256 digests.
- Each application image carries a 128-byte target descriptor immediately
  after the ESP32 image header.
- The application verifies signature and compatibility before erasing, then
  hashes the image read back from flash and validates its ESP32 structure.
- The bootloader independently validates image identity, descriptor CRC,
  segment ranges, entry point, and ESP32 checksum before copying any segment
  into RAM.
- Boot state has its own versioned, CRC-protected 32-byte record format stored
  redundantly in two sectors.

The old text manifest and prototype boot-state format are intentionally not
supported. The development unit is reinstalled over USB.

## Security limits

Releases are signed, not encrypted. The relay and network are untrusted, but
the device verifies the release signature and image digest. The bootloader's
image descriptor is an independent compatibility check, not a cryptographic
signature.

Secure Boot and flash encryption are currently disabled on the development
ESP32. Someone with physical flash access can replace firmware and read stored
Wi-Fi credentials. Do not burn irreversible security eFuses during this
prototype work. A production security design must include Secure Boot,
key-provisioning, recovery, and signing-key lifecycle procedures.

## Application loop

Implement `appInit()` and `appLoop()` in `main.go`:

- `appInit()` runs once after Wi-Fi connects.
- `appLoop()` runs repeatedly, approximately every 10 ms.
- Keep each call short; represent long-running work as a state machine.
- Avoid infinite loops, blocking network calls, and long sleeps in
  `appLoop()`.

The application runs on the foreground task to avoid allocating another TinyGo
task stack from the constrained heap. OTA checks are synchronous and pause
`appLoop()` while the update is in progress.
