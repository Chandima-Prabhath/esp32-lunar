package main

import (
	"bufio"
	"device/esp"
	"fmt"
	"io"
	"machine"
	"net"
	"net/http"
	"net/url"
	"runtime"
	"strconv"
	"strings"
	"time"

	"esp32-wifi/ota"
	"esp32-wifi/portal"

	"tinygo.org/x/espradio"
	"tinygo.org/x/drivers/netdev"
	nl "tinygo.org/x/drivers/netlink"
	"tinygo.org/x/espradio/netlink"
)

// version is set by the release build: -ldflags="-X main.version=12"
var version = "0"

const (
	checkEvery      = 5 * time.Minute
	appPollInterval = 10 * time.Millisecond
)

func main() {
	// On the first boot after an update this starts the rollback watchdog.
	ota.Start()

	// Wait a moment for the serial monitor to connect
	time.Sleep(2 * time.Second)
	println("Firmware version", version)
	heapReport("after startup")

	cfg, err := ota.LoadConfig()
	heapReport("after LoadConfig")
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

	heapReport("before radio init")
	println("Initializing Wi-Fi radio...")
	link := netlink.Esplink{}
	netdev.UseNetdev(&link)

	// Split radio bring-up into observable stages. NetConnect normally does
	// Enable, Start, Connect, then creates the net device and IP stack.
	println("Radio stage: Enable")
	if err := espradio.Enable(link.Config); err != nil && err != espradio.ErrAlreadyEnabled {
		println("Radio Enable failed:", err.Error())
		machine.CPUReset()
	}
	radioReport("after Enable")

	println("Radio stage: Start")
	if err := espradio.Start(); err != nil {
		println("Radio Start failed:", err.Error())
		machine.CPUReset()
	}
	radioReport("after Start")

	println("Connecting to", cfg.SSID, "...")
	if err := link.NetConnect(&nl.ConnectParams{Ssid: cfg.SSID, Passphrase: cfg.Password}); err != nil {
		println("Wi-Fi connect failed:", err.Error())
		if !ota.Trying() {
			requestSetup()
		}
		machine.CPUReset()
	}
	println("Connected!")
	heapReport("after NetConnect")

	// The application runs on the foreground task. It must return promptly;
	// the loop below calls it repeatedly without allocating another task stack.
	appInit()

	current, _ := strconv.ParseUint(version, 10, 32)
	println("Creating OTA HTTP fetcher")
	fetch := httpFetcher(cfg.URL)
	heapReport("after OTA HTTP fetcher")

	// Check immediately on boot, then periodically. Application callbacks run
	// between checks; an OTA check itself is synchronous and temporarily pauses
	// appLoop while network and flash maintenance are in progress.
	nextCheck := time.Now()
	for {
		appLoop()

		if !time.Now().Before(nextCheck) {
			wait := checkEvery
			// Restart if a network operation hangs for too long.
			stuck := time.AfterFunc(10*time.Minute, machine.CPUReset)
			if err := ota.Check(fetch, uint32(current)); err != nil {
				println("ota:", err.Error())
				wait = 15 * time.Second
			}
			stuck.Stop()
			nextCheck = time.Now().Add(wait)
		}

		// Sleep yields to TinyGo's cooperative scheduler and bounds the
		// application callback rate without creating another goroutine.
		time.Sleep(appPollInterval)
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
	heapReport("before button wait")

	// Avoid creating 30 separate runtime timers with repeated time.Sleep calls.
	// The TinyGo ESP32 heap is constrained, so poll GPIO0 against one deadline.
	deadline := time.Now().Add(3 * time.Second)
	nextReport := time.Now().Add(time.Second)
	for time.Now().Before(deadline) {
		if !button.Get() {
			heapReport("button pressed")
			return true
		}
		if !time.Now().Before(nextReport) {
			heapReport("during button wait")
			nextReport = nextReport.Add(time.Second)
		}
	}
	heapReport("after button wait")
	return false
}

// radioReport includes both the Go heap and espradio's separate DMA arena.
func radioReport(stage string) {
	heapReport(stage)
	used, capacity := espradio.ArenaStats()
	println("RADIO", stage, "arena", used, "of", capacity)
	var stats espradio.Stats
	espradio.ReadStats(&stats)
	stats.Print()
}

// heapReport exposes TinyGo's allocator state at boot checkpoints. This helps
// distinguish a small heap from a leak or an unexpectedly large static image.
func heapReport(stage string) {
	var stats runtime.MemStats
	runtime.ReadMemStats(&stats)
	println("HEAP", stage,
		"alloc", stats.Alloc,
		"inuse", stats.HeapInuse,
		"sys", stats.HeapSys,
		"total", stats.TotalAlloc,
		"objects", stats.HeapObjects)
}

// An RTC register keeps its value across a software restart.
const setupMagic = 0x53455455

func requestSetup() { esp.RTC_CNTL.STORE0.Set(setupMagic) }

func takeSetupRequest() bool {
	wanted := esp.RTC_CNTL.STORE0.Get() == setupMagic
	esp.RTC_CNTL.STORE0.Set(0)
	return wanted
}

// appInit is called once after Wi-Fi is connected. Initialize application
// state here; do not start a goroutine.
var appNextLog time.Time

func appInit() {
	appNextLog = time.Now()
}

// appLoop is called repeatedly from the foreground loop. Keep each call
// short and non-blocking: preserve state between calls instead of sleeping,
// waiting for network I/O, or running an infinite loop. This keeps OTA
// maintenance schedulable without a second goroutine stack.
func appLoop() {
	if time.Now().Before(appNextLog) {
		return
	}
	println("Application running; firmware version", version)
	appNextLog = time.Now().Add(5 * time.Second)
}

// connBody couples an HTTP response body to the TCP connection carrying it.
// net/http.ReadResponse parses the response without using the allocating
// net/http Client/Transport path.
type connBody struct {
	io.ReadCloser
	conn net.Conn
}

func (b *connBody) Close() error {
	err := b.ReadCloser.Close()
	if closeErr := b.conn.Close(); err == nil {
		err = closeErr
	}
	return err
}

// httpFetcher is a small streaming HTTP/1.1 client for the OTA fetcher. Using
// http.Get creates the standard Transport and its substantial heap overhead;
// this implementation dials one connection per request and streams the body.
func httpFetcher(base string) ota.Fetcher {
	u, parseErr := url.Parse(strings.TrimRight(base, "/"))
	if parseErr == nil && (u.Scheme != "http" || u.Hostname() == "") {
		parseErr = fmt.Errorf("unsupported update URL %q: use http://host", base)
	}
	return func(path string) (io.ReadCloser, error) {
		if parseErr != nil {
			return nil, parseErr
		}

		port := u.Port()
		if port == "" {
			port = "80"
		}
		conn, err := net.Dial("tcp", net.JoinHostPort(u.Hostname(), port))
		if err != nil {
			return nil, err
		}
		// The outer watchdog resets the board if a transfer never completes.
		_ = conn.SetDeadline(time.Now().Add(10 * time.Minute))

		requestPath := strings.TrimRight(u.EscapedPath(), "/") + "/" + path
		if requestPath == "" {
			requestPath = "/" + path
		}
		request := "GET " + requestPath + " HTTP/1.1\r\nHost: " + u.Host +
			"\r\nUser-Agent: esp32-lunar\r\nConnection: close\r\n\r\n"
		if _, err := io.WriteString(conn, request); err != nil {
			conn.Close()
			return nil, err
		}

		req := &http.Request{Method: http.MethodGet, Close: true}
		resp, err := http.ReadResponse(bufio.NewReaderSize(conn, 512), req)
		if err != nil {
			conn.Close()
			return nil, err
		}
		if resp.StatusCode != http.StatusOK {
			resp.Body.Close()
			conn.Close()
			return nil, fmt.Errorf("GET %s: %s", path, resp.Status)
		}
		return &connBody{ReadCloser: resp.Body, conn: conn}, nil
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
