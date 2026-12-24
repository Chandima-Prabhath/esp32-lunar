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

Do the parts in order. You need:

- TinyGo 0.45, Go, and esptool (`pip install esptool`)
- Node.js 22.19 or newer (only for deploying the relay)
- A free [Cloudflare account](https://dash.cloudflare.com/sign-up). No domain is needed.
- This repository public, because the relay downloads releases without a login

Change your Wi-Fi password if you have not: an old one is in this repo's git history.

### 1. Signing key

Skip this if `ota/pubkey.go` already holds a key and releases are being
published. Running `keygen` again would lock out boards you have flashed.

```
go run ./tools/ota keygen
gh secret set OTA_PRIVATE_KEY < ota_private_key.txt
```

Without the `gh` tool, add the secret on GitHub under **Settings > Secrets and
variables > Actions > New repository secret**. Commit `ota/pubkey.go` and push.
Back up `ota_private_key.txt` and never commit it.

Check the repository's **Releases** page: the latest one must have `app-a.bin`,
`app-b.bin`, `manifest.sig` and `manifest.txt`.

### 2. Cloudflare Worker (the relay)

The board cannot do HTTPS and GitHub only serves HTTPS. The small program in
`relay/worker.js` sits between them. It needs no secrets or settings.

If you forked this repo, first change `REPO` at the top of `relay/worker.js`.

```
cd relay
npx wrangler login    # opens a browser; click Allow
npx wrangler deploy
```

- On a remote machine or container, use `npx wrangler login --device`.
- If `npx` asks to install Wrangler, answer yes.
- On a new account you may be asked to register a `workers.dev` subdomain. Pick
  any free name. If the terminal does not ask, open **Workers & Pages** in the
  Cloudflare dashboard to set it up, then deploy again.

The deploy prints your address, like
`https://esp32-lunar-ota.YOURNAME.workers.dev`. **Use it with `http://`** from
here on.

Check it (in PowerShell type `curl.exe`):

```
curl -i http://esp32-lunar-ota.YOURNAME.workers.dev/latest/metadata.bin
```

You should see `200 OK` and a small binary response (about 320 bytes). This
endpoint bundles the signed manifest into one response so the ESP32 only needs
one TCP connection for an update check. A new address can take a few minutes
to start working.

| You see | Cause |
|---|---|
| `200 OK` and a small binary response | Working |
| `404` with `upstream error` | No release yet, the repo is private, or `REPO` is wrong |
| `404` with `not found` | The path is mistyped |
| `301` or `308` | HTTP is being redirected. On your own domain, turn off "Always Use HTTPS" |

Pushing to GitHub does not redeploy the Worker. Run `npx wrangler deploy` again
if you change `relay/worker.js`.

### 3. Flash the board over USB

From the repository root:

```
esptool --port /dev/ttyUSB0 flash-id     # expect ESP32 and 4MB or more
./flash-esp32.sh /dev/ttyUSB0
```

On Linux, if the port gives "permission denied", add yourself to the `dialout`
group and log in again. Some boards need the BOOT button held while connecting.

### 4. Enter your Wi-Fi details on your phone

A board without settings opens its own setup network:

1. Join the Wi-Fi **esp32-lunar-setup**, password **lunarsetup**.
2. The setup page should open by itself. If not, open <http://192.168.4.1>.
   Turning mobile data off can help.
3. Enter your Wi-Fi name (2.4 GHz only) and password, then press
   **Save and restart**. The update server is managed by the firmware and is
   not exposed in the customer setup page.

The settings are kept across updates. To change them, restart the board and
press **BOOT** when the serial log asks (don't hold it during reset). If the
board cannot join your network, the setup network opens for 5 minutes, then it
tries again.

Anyone nearby who knows the setup password can use the page while it is open.
Change `APPassword` in `portal/radio.go` to use your own.

### 5. Watch the first update

```
tinygo monitor -port=/dev/ttyUSB0
```

A USB build is version 0, so the board installs the newest release right away:

```
ota-boot: starting slot A
Firmware version 0
Connected!
ota: installing version 3 (... bytes) into slot b
ota: installed, restarting
ota-boot: starting slot B
ota: trying new firmware
ota: new firmware confirmed
```

Your version number will differ. To keep a local build instead, give it a higher
number: `./flash-esp32.sh /dev/ttyUSB0 100000`.

From now on, pushing code to `main` updates the board. Changes only to `.md`
files or `relay/` do not make a release.

## Troubleshooting

| Serial log says | Do this |
|---|---|
| `setup: join Wi-Fi ...` | No settings yet: do step 4 |
| `Wi-Fi connect failed` | Join the setup network and check the name and password (step 4) |
| `ota: GET ...` or a connection error | Run the `curl` check in step 2 |
| `manifest signature is not valid` | The board's `ota/pubkey.go` and the GitHub secret differ, or a release was published mid-check. If it repeats, flash over USB again |
| `update N was not confirmed, rolling back` | That version failed. Fix it and push again |
| `not started by the OTA bootloader` | It was flashed with `tinygo flash`. Use `./flash-esp32.sh` |

## Writing your application

Implement `appInit()` and `appLoop()` in `main.go`:

- `appInit()` runs once after Wi-Fi connects. Initialize your application state
  here; do not start a background goroutine.
- `appLoop()` is called repeatedly, approximately every 10 ms. Do a small
  amount of work and return promptly. Keep state in package-level variables or
  structs so work can continue over multiple calls.
- Do not use an infinite loop, `time.Sleep`, blocking network calls, or waits
  inside `appLoop()`. Represent long-running work as a state machine and
  advance it a little on each call.

For example, schedule periodic work by keeping a deadline:

```go
var nextSample time.Time

func appInit() {
    nextSample = time.Now()
}

func appLoop() {
    if time.Now().Before(nextSample) {
        return
    }
    readSensor() // Must itself return promptly.
    nextSample = time.Now().Add(time.Second)
}
```

The application runs on the foreground task rather than a separate goroutine.
This avoids allocating another TinyGo task stack from the already constrained
heap. The OTA check is synchronous, so `appLoop()` is paused while an update
check or installation is in progress; design time-sensitive application work
to tolerate that maintenance pause. The 10 ms loop sleep yields to TinyGo's
cooperative scheduler so runtime and networking tasks can make progress.

Each release's version is the workflow run number. A new image has 120 seconds
to reach the server and verify the manifest, which confirms it. A crash, hang,
power cut or reset before that rolls it back, and that version is not tried
again. Push a new commit to retry.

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
