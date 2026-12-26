// Package app implements the bounded local Moon Lamp control plane.
//
// The product LED driver is intentionally simulated until the strip and
// electrical interface are selected. The development board LED is not used
// as the product output.
package app

import (
	"context"
	_ "embed"
	"errors"
	"net"
	"net/netip"
	"strconv"
	"sync/atomic"
	"time"

	"esp32-wifi/internal/resource"

	"github.com/soypat/lneto/http/httphi"
	"github.com/soypat/lneto/tcp"
	"github.com/soypat/lneto/x/xnet"
)

const (
	controlPort = 80
	requestTTL  = 8 * time.Second

	powerMask       = uint32(1)
	brightnessMask  = uint32(0xff << 8)
	sceneMask       = uint32(0xff << 16)
	brightnessShift = 8
	sceneShift      = 16

	sceneSteady = uint32(0)
	sceneBreath = uint32(1)
	scenePulse  = uint32(2)
)

var (
	stateJSONBuffer [128]byte

	// Initial state: powered on, 65% brightness, steady scene.
	controlState  uint32 = powerMask | (65 << brightnessShift) | (sceneSteady << sceneShift)
	renderedLevel uint32
	requestCount    uint32
	activeConnections uint32
	serverPaused    uint32
	serverStack     *xnet.StackGo
	serverListener  net.Listener
	acceptDone      chan struct{}
	controlRouter   httphi.Router
)

//go:embed index.html
var indexHTML []byte

// Start configures the bounded router and opens the first listener.
func Start(stack *xnet.StackGo) error {
	serverStack = stack
	var mux httphi.MuxSlice
	mux.Handle("GET /", handleIndex)
	mux.Handle("GET /api/state", handleState)
	mux.Handle("GET /api/power/{value}", handlePower)
	mux.Handle("GET /api/brightness/{value}", handleBrightness)
	mux.Handle("GET /api/scene/{value}", handleScene)

	cfg := httphi.RouterConfig{
		FixedNumGoroutines:          1,
		RequestHeaderBufferSize:     768,
		ResponseHeaderMinBufferSize: 128,
		RequestNumHeaderKVCap:       12,
	}
	if err := controlRouter.Configure(&mux, cfg); err != nil {
		return err
	}
	if err := openListener(); err != nil {
		controlRouter.Shutdown()
		return err
	}
	println("control: bounded HTTP server ready on port 80")
	return nil
}

// openListener reserves the stack's single TCP-port slot for the control
// plane. OTA closes it before opening its outbound connection.
func openListener() error {
	socket, err := serverStack.SocketNetip(
		context.Background(),
		"tcp4",
		xnet.AF_INET,
		xnet.SOCK_STREAM,
		netip.AddrPortFrom(netip.IPv4Unspecified(), controlPort),
		netip.AddrPort{},
	)
	if err != nil {
		return err
	}
	listener, ok := socket.(net.Listener)
	if !ok {
		return net.ErrClosed
	}
	serverListener = listener
	acceptDone = make(chan struct{})
	atomic.StoreUint32(&serverPaused, 0)
	go acceptLoop(listener, acceptDone)
	return nil
}

// Pause stops accepting new clients and waits for accepted work to drain.
// Closing the listener releases the only TCP-port slot for an OTA dial.
func Pause() error {
	if atomic.SwapUint32(&serverPaused, 1) != 0 {
		return nil
	}
	listener := serverListener
	if listener != nil {
		_ = listener.Close()
	}
	if acceptDone != nil {
		<-acceptDone
	}
	serverListener = nil
	acceptDone = nil
	deadline := time.Now().Add(requestTTL + time.Second)
	for Busy() && time.Now().Before(deadline) {
		time.Sleep(10 * time.Millisecond)
	}
	if Busy() {
		return errRequestDrain
	}
	// Close leaves a listener node registered while it still owns accepted
	// handles. With the request drained, Abort releases that node immediately,
	// returning the single TCP-port slot to the OTA dialer.
	if raw, ok := listener.(interface{ LnetoListener() *tcp.Listener }); ok {
		raw.LnetoListener().Abort()
	}
	return nil
}

// Resume reopens the local listener after OTA has released the TCP stack.
func Resume() error {
	if atomic.LoadUint32(&serverPaused) == 0 {
		return nil
	}
	return openListener()
}

func acceptLoop(listener net.Listener, done chan struct{}) {
	defer close(done)
	// The TCP pool contains exactly one connection. Reuse this wrapper rather
	// than allocating one per request; Close tracks the full exchange lifetime,
	// including httphi's release of the underlying TCP connection.
	var tracked trackedConn
	for {
		conn, err := listener.Accept()
		if err != nil {
			if atomic.LoadUint32(&serverPaused) != 0 {
				return
			}
			time.Sleep(100 * time.Millisecond)
			continue
		}
		if atomic.LoadUint32(&serverPaused) != 0 || tracked.Conn != nil {
			_ = conn.Close()
			continue
		}
		_ = conn.SetDeadline(time.Now().Add(requestTTL))
		tracked.Conn = conn
		atomic.AddUint32(&activeConnections, 1)
		if err := controlRouter.Handle(&tracked); err != nil {
			_ = tracked.Close()
		}
	}
}

type trackedConn struct{ net.Conn }

func (c *trackedConn) Close() error {
	if c.Conn == nil {
		return nil
	}
	conn := c.Conn
	err := conn.Close()
	c.Conn = nil
	atomic.AddUint32(&activeConnections, ^uint32(0))
	return err
}

var errRequestDrain = errors.New("control request did not drain before OTA deadline")

// Busy remains true until httphi releases the underlying TCP connection.
func Busy() bool { return atomic.LoadUint32(&activeConnections) != 0 }

// Poll advances the simulated output at the application cadence. It performs
// only integer arithmetic and stores one scalar; no timers, goroutines,
// formatting, or per-tick heap allocations are used.
func Poll() {
	state := atomic.LoadUint32(&controlState)
	if state&powerMask == 0 {
		atomic.StoreUint32(&renderedLevel, 0)
		return
	}
	brightness := (state & brightnessMask) >> brightnessShift
	scene := (state & sceneMask) >> sceneShift
	scale := uint32(255)
	phase := uint32(time.Now().UnixMilli()/100) % 20

	switch scene {
	case sceneBreath:
		if phase < 10 {
			scale = phase * 255 / 9
		} else {
			scale = (19 - phase) * 255 / 9
		}
	case scenePulse:
		if phase >= 2 {
			scale = 0
		}
	}
	atomic.StoreUint32(&renderedLevel, brightness*scale/255)
}

func handleIndex(exch *httphi.Exchange) {
	recordRequest()
	_ = exch.Respond(httphi.StatusOK, "text/html; charset=utf-8", indexHTML)
}

func handleState(exch *httphi.Exchange) {
	recordRequest()
	writeState(exch)
}

func handlePower(exch *httphi.Exchange) {
	recordRequest()
	value := exch.PathValue("value")
	switch {
	case equalPathValue(value, "on"), equalPathValue(value, "1"):
		updateState(powerMask, powerMask)
	case equalPathValue(value, "off"), equalPathValue(value, "0"):
		updateState(powerMask, 0)
	default:
		_ = exch.RespondString(httphi.StatusBadRequest, "text/plain", "power must be on or off\n")
		return
	}
	writeState(exch)
}

func handleBrightness(exch *httphi.Exchange) {
	recordRequest()
	value, ok := parseBrightness(exch.PathValue("value"))
	if !ok {
		_ = exch.RespondString(httphi.StatusBadRequest, "text/plain", "brightness must be 0..100\n")
		return
	}
	updateState(brightnessMask, uint32(value)<<brightnessShift)
	writeState(exch)
}

func handleScene(exch *httphi.Exchange) {
	recordRequest()
	scene, ok := parseScene(exch.PathValue("value"))
	if !ok {
		_ = exch.RespondString(httphi.StatusBadRequest, "text/plain", "scene must be steady, breathing, or pulse\n")
		return
	}
	updateState(sceneMask, scene<<sceneShift)
	writeState(exch)
}

func recordRequest() {
	n := atomic.AddUint32(&requestCount, 1)
	if n&15 == 0 {
		resource.Report("app HTTP requests")
	}
}

func updateState(mask, value uint32) {
	for {
		old := atomic.LoadUint32(&controlState)
		next := old&^mask | value&mask
		if atomic.CompareAndSwapUint32(&controlState, old, next) {
			return
		}
	}
}

func writeState(exch *httphi.Exchange) {
	state := atomic.LoadUint32(&controlState)
	power := state&powerMask != 0
	brightness := (state & brightnessMask) >> brightnessShift
	scene := (state & sceneMask) >> sceneShift
	output := atomic.LoadUint32(&renderedLevel)
	requests := atomic.LoadUint32(&requestCount)

	buf := stateJSONBuffer[:0]
	buf = append(buf, `{"power":`...)
	if power {
		buf = append(buf, "true"...)
	} else {
		buf = append(buf, "false"...)
	}
	buf = append(buf, `,"brightness":`...)
	buf = strconv.AppendUint(buf, uint64(brightness), 10)
	buf = append(buf, `,"scene":"`...)
	buf = append(buf, sceneName(scene)...)
	buf = append(buf, `","output":`...)
	buf = strconv.AppendUint(buf, uint64(output), 10)
	buf = append(buf, `,"requests":`...)
	buf = strconv.AppendUint(buf, uint64(requests), 10)
	buf = append(buf, '}', '\n')
	_ = exch.StageHeader("Cache-Control", "no-store")
	_ = exch.Respond(httphi.StatusOK, "application/json", buf)
}

func sceneName(scene uint32) string {
	switch scene {
	case sceneBreath:
		return "breathing"
	case scenePulse:
		return "pulse"
	default:
		return "steady"
	}
}

func parseBrightness(s []byte) (uint8, bool) {
	if len(s) == 0 || len(s) > 3 {
		return 0, false
	}
	var value uint16
	for i := 0; i < len(s); i++ {
		c := s[i]
		if c < '0' || c > '9' {
			return 0, false
		}
		value = value*10 + uint16(c-'0')
		if value > 100 {
			return 0, false
		}
	}
	return uint8(value), true
}

func parseScene(s []byte) (uint32, bool) {
	switch {
	case equalPathValue(s, "steady"):
		return sceneSteady, true
	case equalPathValue(s, "breathing"):
		return sceneBreath, true
	case equalPathValue(s, "pulse"):
		return scenePulse, true
	default:
		return 0, false
	}
}

// equalPathValue compares a router-owned byte slice without converting it to
// string, keeping request parsing allocation-free.
func equalPathValue(value []byte, expected string) bool {
	if len(value) != len(expected) {
		return false
	}
	for i := range value {
		if value[i] != expected[i] {
			return false
		}
	}
	return true
}
