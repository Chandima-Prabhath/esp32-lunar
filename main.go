package main

import (
	"device/esp"
	"esp32-wifi/app"
	"errors"
	"io"
	"machine"
	"net"
	"net/url"
	"runtime"
	"strconv"
	"strings"
	"time"

	"esp32-wifi/internal/resource"
	"esp32-wifi/ota"
	"esp32-wifi/portal"

	"github.com/soypat/lneto/http/httpraw"
	"tinygo.org/x/drivers/netdev"
	nl "tinygo.org/x/drivers/netlink"
	"tinygo.org/x/espradio"
	"tinygo.org/x/espradio/netlink"
)

// version is set by the release build: -ldflags="-X main.version=12"
var version = "0"

const (
	checkEvery      = 5 * time.Minute
	appPollInterval = 100 * time.Millisecond
)

func main() {
	// On the first boot after an update this starts the rollback watchdog.
	ota.Start()

	// Wait a moment for the serial monitor to connect
	time.Sleep(2 * time.Second)
	println("Firmware version", version)
	println("CPU frequency:", machine.CPUFrequency(), "Hz")
	resource.Report("boot start")
	cfg, err := ota.LoadConfig()
	// A new image on trial must not wait for a person: it restarts instead,
	// and the bootloader rolls it back.
	if !ota.Trying() {
		switch {
		case err != nil:
			setup(cfg, 0, "configuration unavailable")
		case takeSetupRequest():
			// Wi-Fi failed last time. Give up after a while and retry, in case
			// the router was only off.
			println("Boot decision: previous station connection failure requested setup")
			setup(cfg, 5*time.Minute, "previous station connection failure")
		case buttonPressed():
			setup(cfg, 10*time.Minute, "BOOT button")
		}
	} else if err != nil {
		failure("Config: " + err.Error())
	}

	println("Initializing Wi-Fi radio...")
	link := netlink.Esplink{}
	// Keep the network footprint bounded: one accepted control connection,
	// one queue slot, and deliberately small per-connection buffers. OTA uses
	// the same single TCP-port slot after the control listener is paused.
	link.TCP = netlink.TCPConfig{
		PoolSize:  1,
		QueueSize: 1,
		TxBufSize: 2048,
		RxBufSize: 512,
	}
	link.Config = espradio.Config{Logging: espradio.LogLevelNone}
	netdev.UseNetdev(&link)

	// Split radio bring-up into observable stages. NetConnect normally does
	// Enable, Start, Connect, then creates the net device and IP stack.
	println("Radio stage: Enable")
	if err := espradio.Enable(link.Config); err != nil && err != espradio.ErrAlreadyEnabled {
		println("Radio Enable failed:", err.Error())
		resource.Report("radio enable failed")
		machine.CPUReset()
	}

	println("Radio stage: Start")
	if err := espradio.Start(); err != nil {
		println("Radio Start failed:", err.Error())
		resource.Report("radio start failed")
		machine.CPUReset()
	}

	println("Connecting to", cfg.SSID, "...")
	resource.Report("before station connect")
	if err := link.NetConnect(&nl.ConnectParams{Ssid: cfg.SSID, Passphrase: cfg.Password}); err != nil {
		println("Wi-Fi connect failed:", err.Error())
		resource.Report("station connect failed")
		if !ota.Trying() {
			requestSetup()
			println("Wi-Fi failure: setup request stored for next boot")
		}
		resource.Report("before reset after station failure")
		machine.CPUReset()
	}
	println("Connected!")
	// DHCP and stack setup create short-lived objects. Reclaim them once at
	// this lifecycle boundary, before the OTA transport is initialized.
	runtime.GC()
	resource.Report("after Wi-Fi")

	// Initialize the local application before the first OTA check. The TCP
	// listener is opened only after that first check because this stack has a
	// single active TCP-port slot shared by listeners and outbound dials.
	appInit()
	resource.Report("after app init")

	current, _ := strconv.ParseUint(version, 10, 32)
	fetch := httpFetcher(cfg.URL)
	nextCheck := time.Now()
	appStarted := false
	for {
		appLoop()

		if !time.Now().Before(nextCheck) && (!appStarted || !app.Busy()) {
			if appStarted {
				// Close the listener and drain its one accepted connection before
				// OTA uses the stack's only active TCP-port slot.
				if err := app.Pause(); err != nil {
					failure("Control server pause: " + err.Error())
				}
				runtime.GC()
			}

			wait := checkEvery
			println("OTA: checking release")
			resource.Report("before OTA")
			otaErr := ota.Check(fetch, uint32(current))
			runtime.GC()
			resource.Report("after OTA")
			if otaErr != nil {
				println("ota:", otaErr.Error())
				wait = 15 * time.Second
			}

			if appStarted {
				if err := app.Resume(); err != nil {
					failure("Control server resume: " + err.Error())
				}
			} else {
				if addr, err := link.Addr(); err == nil {
					println("Moon Lamp control: http://", addr.String())
				}
				if err := app.Start(link.StackGo()); err != nil {
					failure("Control server: " + err.Error())
				}
				appStarted = true
				resource.Report("after app server")
			}
			nextCheck = time.Now().Add(wait)
		}

		// Yield at 10 Hz rather than waking the application every 10 ms.
		time.Sleep(appPollInterval)
	}
}

// setup runs the captive portal, then restarts the board.
func setup(cfg ota.Config, timeout time.Duration, reason string) {
	println("Setup: starting captive portal; reason:", reason)
	resource.Report("before portal")
	if err := portal.Run(cfg, timeout); err != nil {
		resource.Report("portal startup failed")
		failure("Setup network: " + err.Error())
	}
	println("Setup: portal ended; restarting")
	resource.Report("before reset after portal")
	machine.CPUReset()
}

// buttonPressed gives three seconds to press BOOT to change the settings.
// (Holding it during reset would start the ROM's USB download mode instead.)
func buttonPressed() bool {
	button := machine.GPIO0
	button.Configure(machine.PinConfig{Mode: machine.PinInputPullup})
	println("Press BOOT now to open Wi-Fi setup")

	// Avoid creating 30 separate runtime timers with repeated time.Sleep calls.
	// The TinyGo ESP32 heap is constrained, so poll GPIO0 against one deadline.
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		if !button.Get() {
			return true
		}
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

// The application blinks the board's built-in LED without blocking the
// foreground loop. A deadline-based state machine lets OTA maintenance run
// between LED transitions and naturally resumes after a synchronous OTA check.
var (
	appLEDOn      bool
	nextLEDChange time.Time
)

// appInit is called once after Wi-Fi connects. Initialize application
// state here; do not start a goroutine.
func appInit() {
	configureStatusLED()
	appLEDOn = false
	setStatusLED(false)
	nextLEDChange = time.Now().Add(500 * time.Millisecond)
}

// appLoop is called repeatedly from the foreground loop. Keep each call
// short and non-blocking so OTA maintenance remains schedulable.
func appLoop() {
	now := time.Now()
	if now.Before(nextLEDChange) {
		return
	}

	appLEDOn = !appLEDOn
	setStatusLED(appLEDOn)
	// Schedule from now rather than trying to catch up after an OTA pause.
	nextLEDChange = now.Add(500 * time.Millisecond)
}

// One OTA request is active at a time. Keep the response parser and request
// bytes in static storage so opening the next request does not allocate a
// 1 KiB response object or temporary request strings.
type httpResponseBody struct {
	conn      net.Conn
	header    httpraw.HeaderV1
	headerBuf [1024]byte
	prefix    []byte
	remaining int64
}

var (
	otaHTTPBody    httpResponseBody
	otaHTTPRequest [512]byte
	errHTTPHeaderTooLarge = errors.New("OTA HTTP response headers exceed 1024 bytes")
	errHTTPStatus         = errors.New("OTA server returned a non-200 HTTP status")
	errHTTPTransfer       = errors.New("OTA server must use Content-Length, not transfer encoding")
	errHTTPContentLength  = errors.New("OTA response requires a valid Content-Length")
	errHTTPBodyLength     = errors.New("OTA response body exceeds Content-Length")
	errHTTPShortWrite     = errors.New("short write while sending OTA request")
)

func (b *httpResponseBody) Read(p []byte) (int, error) {
	if len(p) == 0 {
		return 0, nil
	}
	if b.remaining == 0 {
		return 0, io.EOF
	}
	if len(b.prefix) > 0 {
		n := copy(p, b.prefix)
		b.prefix = b.prefix[n:]
		b.remaining -= int64(n)
		return n, nil
	}
	if b.conn == nil {
		return 0, io.ErrClosedPipe
	}
	if int64(len(p)) > b.remaining {
		p = p[:int(b.remaining)]
	}
	n, err := b.conn.Read(p)
	b.remaining -= int64(n)
	return n, err
}

func (b *httpResponseBody) Close() error {
	if b.conn == nil {
		return nil
	}
	err := b.conn.Close()
	b.conn = nil
	b.prefix = nil
	b.remaining = 0
	return err
}

func appendRequestString(dst []byte, value string) ([]byte, bool) {
	if len(value) > cap(dst)-len(dst) {
		return dst, false
	}
	return append(dst, value...), true
}

func closeHTTPError(conn net.Conn, err error) (io.ReadCloser, error) {
	_ = conn.Close()
	otaHTTPBody.conn = nil
	otaHTTPBody.prefix = nil
	otaHTTPBody.remaining = 0
	return nil, err
}

// httpFetcher is a bounded-memory HTTP/1.1 client for the OTA relay. URL
// authority and path parsing happen once; request and response storage is
// reused for each sequential metadata or firmware request.
func httpFetcher(base string) ota.Fetcher {
	u, parseErr := url.Parse(strings.TrimRight(base, "/"))
	if parseErr == nil && (u.Scheme != "http" || u.Hostname() == "" ||
		u.User != nil || u.RawQuery != "" || u.Fragment != "") {
		parseErr = errors.New("unsupported update URL: use http://host with no query or fragment")
	}
	var dialAddress, hostHeader, pathPrefix string
	if parseErr == nil {
		port := u.Port()
		if port == "" {
			port = "80"
		}
		dialAddress = net.JoinHostPort(u.Hostname(), port)
		hostHeader = u.Host
		pathPrefix = strings.TrimRight(u.EscapedPath(), "/")
	}
	return func(path string) (io.ReadCloser, error) {
		if parseErr != nil {
			return nil, parseErr
		}
		conn, err := net.Dial("tcp", dialAddress)
		if err != nil {
			return nil, err
		}
		body := &otaHTTPBody
		body.conn = conn
		body.prefix = nil
		body.remaining = 0
		if err := conn.SetDeadline(time.Now().Add(10 * time.Minute)); err != nil {
			return closeHTTPError(conn, err)
		}

		request := otaHTTPRequest[:0]
		var ok bool
		for _, part := range [...]string{"GET ", pathPrefix, "/", path, " HTTP/1.1\r\nHost: ", hostHeader,
			"\r\nUser-Agent: esp32-lunar\r\nConnection: close\r\n\r\n"} {
			request, ok = appendRequestString(request, part)
			if !ok {
				return closeHTTPError(conn, errors.New("OTA request exceeds fixed buffer"))
			}
		}
		for len(request) > 0 {
			n, writeErr := conn.Write(request)
			if writeErr != nil {
				return closeHTTPError(conn, writeErr)
			}
			if n == 0 {
				return closeHTTPError(conn, errHTTPShortWrite)
			}
			request = request[n:]
		}

		body.header.ConfigBufferGrowth(false)
		body.header.Reset(body.headerBuf[:0], 12)
		for {
			if body.header.BufferFree() == 0 {
				return closeHTTPError(conn, errHTTPHeaderTooLarge)
			}
			_, readErr := body.header.ReadFromLimited(conn, body.header.BufferFree())
			if readErr != nil {
				return closeHTTPError(conn, readErr)
			}
			needMore, parseErr := body.header.TryParse(true)
			if parseErr != nil {
				if parseErr == httpraw.ErrNeedMoreData && needMore {
					continue
				}
				return closeHTTPError(conn, parseErr)
			}
			if !needMore {
				break
			}
		}

		status, _ := body.header.Status()
		if len(status) != 3 || status[0] != '2' || status[1] != '0' || status[2] != '0' {
			return closeHTTPError(conn, errHTTPStatus)
		}
		if len(body.header.GetFold("Transfer-Encoding")) != 0 {
			return closeHTTPError(conn, errHTTPTransfer)
		}
		length, present, err := body.header.ContentLength()
		if err != nil || !present || length < 0 {
			return closeHTTPError(conn, errHTTPContentLength)
		}
		body.prefix, err = body.header.Body()
		if err != nil {
			return closeHTTPError(conn, err)
		}
		if int64(len(body.prefix)) > length {
			return closeHTTPError(conn, errHTTPBodyLength)
		}
		body.remaining = length
		return body, nil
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
