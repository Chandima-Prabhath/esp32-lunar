package main

import (
	"device/esp"
	"fmt"
	"io"
	"machine"
	"net/http"
	"strconv"
	"time"

	"esp32-wifi/ota"
	"esp32-wifi/portal"

	"tinygo.org/x/drivers/netdev"
	nl "tinygo.org/x/drivers/netlink"
	"tinygo.org/x/espradio/netlink"
)

// version is set by the release build: -ldflags="-X main.version=12"
var version = "0"

const checkEvery = 5 * time.Minute

func main() {
	// On the first boot after an update this starts the rollback watchdog.
	ota.Start()

	// Wait a moment for the serial monitor to connect
	time.Sleep(2 * time.Second)
	println("Firmware version", version)

	cfg, err := ota.LoadConfig()
	// A new image on trial must not wait for a person: it restarts instead,
	// and the bootloader rolls it back.
	if !ota.Trying() {
		switch {
		case err != nil:
			setup(cfg, 0)
		case takeSetupRequest():
			// Wi-Fi failed last time. Give up after a while and retry, in case
			// the router was only off.
			setup(cfg, 5*time.Minute)
		case buttonPressed():
			setup(cfg, 10*time.Minute)
		}
	} else if err != nil {
		failure("Config: " + err.Error())
	}

	println("Initializing Wi-Fi radio...")
	link := netlink.Esplink{}
	netdev.UseNetdev(&link)

	println("Connecting to", cfg.SSID, "...")
	if err := link.NetConnect(&nl.ConnectParams{Ssid: cfg.SSID, Passphrase: cfg.Password}); err != nil {
		println("Wi-Fi connect failed:", err.Error())
		if !ota.Trying() {
			requestSetup()
		}
		machine.CPUReset()
	}
	println("Connected!")

	// Put your application here, in its own goroutine.
	go app()

	current, _ := strconv.ParseUint(version, 10, 32)
	fetch := httpFetcher(cfg.URL)
	for {
		wait := checkEvery
		// http.Get has no timeout here, so restart if a transfer hangs.
		stuck := time.AfterFunc(10*time.Minute, machine.CPUReset)
		if err := ota.Check(fetch, uint32(current)); err != nil {
			println("ota:", err.Error())
			wait = 15 * time.Second
		}
		stuck.Stop()
		time.Sleep(wait)
	}
}

// setup runs the captive portal, then restarts the board.
func setup(cfg ota.Config, timeout time.Duration) {
	if err := portal.Run(cfg, timeout); err != nil {
		failure("Setup network: " + err.Error())
	}
	machine.CPUReset()
}

// buttonPressed gives three seconds to press BOOT to change the settings.
// (Holding it during reset would start the ROM's USB download mode instead.)
func buttonPressed() bool {
	button := machine.GPIO0
	button.Configure(machine.PinConfig{Mode: machine.PinInputPullup})
	println("Press BOOT now to open Wi-Fi setup")
	for range 30 {
		if !button.Get() {
			return true
		}
		time.Sleep(100 * time.Millisecond)
	}
	return false
}

// An RTC register keeps its value across a software restart.
const setupMagic = 0x53455455

func requestSetup() { esp.RTC_CNTL.STORE0.Set(setupMagic) }

func takeSetupRequest() bool {
	wanted := esp.RTC_CNTL.STORE0.Get() == setupMagic
	esp.RTC_CNTL.STORE0.Set(0)
	return wanted
}

func app() {
	for {
		println("Still alive and connected! version", version)
		time.Sleep(5 * time.Second)
	}
}

func httpFetcher(base string) ota.Fetcher {
	return func(path string) (io.ReadCloser, error) {
		resp, err := http.Get(base + "/" + path)
		if err != nil {
			return nil, err
		}
		if resp.StatusCode != http.StatusOK {
			resp.Body.Close()
			return nil, fmt.Errorf("GET %s: %s", path, resp.Status)
		}
		return resp.Body, nil
	}
}

// failure reports a fatal error and restarts, so a passing problem such as a
// router that is still booting does not leave the board stuck.
func failure(msg string) {
	for i := 0; i < 30; i++ {
		println("FATAL:", msg)
		time.Sleep(time.Second)
	}
	machine.CPUReset()
}
