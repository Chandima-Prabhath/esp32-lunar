# esp32-lunar

TinyGo firmware for a classic ESP32 (4 MB flash) with over-the-air updates from
GitHub releases.

```
push to main -> GitHub Actions builds and signs -> GitHub release
                                                        |
ESP32 <-- plain HTTP -- relay (Cloudflare Worker) <-----+
```

The board checks every 5 minutes. It installs a release into the slot it is not
running from, verifies it, and restarts into it. If the new firmware does not
confirm itself, the previous one comes back.

## One-time setup

You need TinyGo 0.45, Go, and `pip install esptool`.

1. **Change your Wi-Fi password.** The old one is in this repo's git history.
2. **Make the signing key** and add it to GitHub:
   ```
   go run ./tools/ota keygen
   gh secret set OTA_PRIVATE_KEY < ota_private_key.txt
   ```
   Commit `ota/pubkey.go`. Back up `ota_private_key.txt` somewhere safe and never
   commit it. If you lose it, boards can only be updated over USB.
3. **Deploy the relay:** `cd relay && npx wrangler deploy`. Then check that plain
   HTTP is not redirected (there must be no `301` to https):
   ```
   curl -i http://esp32-lunar-ota.<your-subdomain>.workers.dev/nothing
   ```
   You want `404 not found`. If you get a redirect, use a custom domain with
   "Always Use HTTPS" turned off.
4. **Push to main** and wait for the release to appear.
5. **Flash over USB** (bootloader and firmware): `./flash-esp32.sh /dev/ttyUSB0`
6. **Store your Wi-Fi details** on the board:
   ```
   export WIFI_SSID='your network'
   read -rs -p 'Wi-Fi password: ' WIFI_PASSWORD; export WIFI_PASSWORD; echo
   go run ./tools/ota config -url http://esp32-lunar-ota.<your-subdomain>.workers.dev
   esptool --chip esp32 --port /dev/ttyUSB0 write-flash 0xA000 config.bin
   rm config.bin
   ```

A USB build is version 0, so the board replaces it with the newest release. To
keep a local build, give it a higher version: `./flash-esp32.sh /dev/ttyUSB0 100000`.

## Writing your application

Put it in `app()` in `main.go`. Each release's version is the workflow run number.

A new image has 120 seconds to reach the server and verify the manifest, which
confirms it. A crash, hang, power cut or reset before that rolls it back, and
that version is not tried again. Push a new commit to retry.

## Flash layout

| Address  | Contents                        |
|----------|---------------------------------|
| 0x1000   | bootloader                      |
| 0x8000   | boot state (2 sectors)          |
| 0xA000   | Wi-Fi and server settings       |
| 0x11000  | slot A (1.9 MB)                 |
| 0x201000 | slot B (1.9 MB)                 |

TinyGo builds each image for address 0x1000. `tools/ota` moves it to a slot by
adjusting the one absolute flash address in it (`_drom_flash_addr`), which works
because slots start at a multiple of 64 KB plus 0x1000. This depends on TinyGo
internals, so keep the TinyGo version pinned and test over USB before upgrading.

## Limits

- Releases are signed, not encrypted. Anyone can download the firmware, so do not
  compile secrets into it.
- The bootloader itself is not updated over the air.
- Secure boot is not enabled: someone with USB access can flash anything, and can
  read your Wi-Fi password from flash.
- Test a local relay with `python3 -m http.server` over a folder containing
  `latest/` and `vN/` copies of the release files.
