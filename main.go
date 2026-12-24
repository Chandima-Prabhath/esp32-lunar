package main

import (
	"fmt"
	"io"
	"machine"
	"net/http"
	"strconv"
	"time"

	"esp32-wifi/ota"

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
	if err != nil {
		failure("Config: " + err.Error())
	}

	println("Initializing Wi-Fi radio...")
	link := netlink.Esplink{}
	netdev.UseNetdev(&link)

	println("Connecting to", cfg.SSID, "...")
	if err := link.NetConnect(&nl.ConnectParams{Ssid: cfg.SSID, Passphrase: cfg.Password}); err != nil {
		failure("Wi-Fi connect failed: " + err.Error())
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
