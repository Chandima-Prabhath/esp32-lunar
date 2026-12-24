//go:build esp32

package ota

import (
	"bytes"
	"crypto/ed25519"
	"crypto/sha256"
	"device/esp"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"machine"
	"runtime"
	"machine/watchdog"
	"strconv"
	"strings"
	"time"
)

// Fetcher opens one file below the update URL, for example "latest/manifest.txt".
type Fetcher func(path string) (io.ReadCloser, error)

// How long a freshly installed image has to call Confirm.
const confirmTimeoutMillis = 120_000

func readState() (s bootState, sector int) {
	sector = -1
	b := make([]byte, stateLen)
	for i := 0; i < 2; i++ {
		if flashRead(stateAddr+uint32(i)*sectorSize, b) != nil {
			continue
		}
		if r, ok := decodeState(b); ok && (sector < 0 || r.seq > s.seq) {
			s, sector = r, i
		}
	}
	return s, sector
}

func writeState(s bootState) error {
	old, sector := readState()
	next := uint32(0)
	if sector == 0 {
		next = 1
	}
	s.seq = old.seq + 1
	addr := stateAddr + next*sectorSize
	if err := flashErase(addr); err != nil {
		return err
	}
	return flashWrite(addr, s.encode())
}

// LoadConfig reads the Wi-Fi and server settings from flash.
func LoadConfig() (Config, error) {
	b := make([]byte, 1024)
	if err := flashRead(configAddr, b); err != nil {
		return Config{}, err
	}
	return decodeConfig(b)
}

// SaveConfig replaces the stored Wi-Fi and server settings.
func SaveConfig(c Config) error {
	b, err := encodeConfig(c)
	if err != nil {
		return err
	}
	if err := flashErase(configAddr); err != nil {
		return err
	}
	return flashWrite(configAddr, b)
}

// Trying reports whether this is the unconfirmed first boot of a new image.
func Trying() bool {
	if _, ok := runningSlot(); !ok {
		return false
	}
	s, _ := readState()
	return s.state == stateTrying
}

// Start must be called first in main. On the first boot of a new image it arms a
// watchdog: if Confirm is not called in time the chip resets and the bootloader
// goes back to the previous image.
func Start() {
	if _, ok := runningSlot(); !ok {
		println("ota: not started by the OTA bootloader, updates are off")
		return
	}
	if s, _ := readState(); s.state == stateTrying {
		println("ota: trying new firmware")
		watchdog.Configure(watchdog.Config{TimeoutMillis: confirmTimeoutMillis})
		watchdog.Start()
	}
}

// Confirm marks the running image as good. Call it once the program has shown
// that it works, at the least that it can reach the update server.
func Confirm() error {
	s, _ := readState()
	if s.state != stateTrying {
		return nil
	}
	s.state = stateConfirmed
	if running, ok := runningSlot(); ok && running != s.active {
		// The bootloader could not load the new image and fell back.
		s.active, s.rejected = running, s.pending
	}
	if err := writeState(s); err != nil {
		return err
	}
	// Stop the watchdog that Start armed (TIMG1 MWDT).
	esp.TIMG1.WDTWPROTECT.Set(0x50D83AA1)
	esp.TIMG1.WDTCONFIG0.Set(0)
	esp.TIMG1.WDTWPROTECT.Set(0)
	println("ota: new firmware confirmed")
	return nil
}

type manifest struct {
	version uint32
	size    [2]uint32
	sum     [2][]byte
}

func fetchSmall(fetch Fetcher, path string) ([]byte, error) {
	println("OTA fetchSmall: opening", path)
	r, err := fetch(path)
	if err != nil {
		println("OTA fetchSmall: open failed")
		return nil, err
	}
	println("OTA fetchSmall: response opened", path)
	data, readErr := io.ReadAll(io.LimitReader(r, 1024))
	closeErr := r.Close()

	// A completed request is a natural memory-reclamation boundary on this
	// constrained target. Drop the response/connection before collecting; the
	// returned data remains reachable by the caller across this collection.
	r = nil
	var before, after runtime.MemStats
	runtime.ReadMemStats(&before)
	runtime.GC()
	runtime.ReadMemStats(&after)
	println("OTA fetchSmall: GC alloc", before.Alloc, "->", after.Alloc)

	if readErr != nil {
		println("OTA fetchSmall: read failed", path)
		return nil, readErr
	}
	if closeErr != nil {
		println("OTA fetchSmall: close failed", path)
		return nil, closeErr
	}
	println("OTA fetchSmall: read complete", path, len(data))
	return data, nil
}

func parseManifest(b []byte) (m manifest, err error) {
	kv := map[string]string{}
	for _, line := range strings.Split(string(b), "\n") {
		k, v, _ := strings.Cut(line, "=")
		kv[k] = v
	}
	num := func(k string) uint32 {
		n, e := strconv.ParseUint(kv[k], 10, 32)
		if e != nil {
			err = errors.New("bad manifest")
		}
		return uint32(n)
	}
	m.version = num("version")
	for i, p := range []string{"a", "b"} {
		m.size[i] = num(p + ".size")
		m.sum[i], _ = hex.DecodeString(kv[p+".sha256"])
		if len(m.sum[i]) != sha256.Size || m.size[i] == 0 || m.size[i] > slotSize {
			err = errors.New("bad manifest")
		}
	}
	return m, err
}

// Check asks the server for the latest release and installs it if it is newer
// than current. After a successful install it restarts the chip. A nil return
// means the server was reached and there was nothing to do.
//
// The manifest must be signed by the owner of publicKey, so the transport does
// not need to be trusted.
func Check(fetch Fetcher, current uint32) error {
	println("OTA Check: enter")
	running, ok := runningSlot()
	if !ok {
		return nil
	}
	println("OTA Check: running slot", running)
	if publicKey == [ed25519.PublicKeySize]byte{} {
		return errors.New("no update key built in: run 'go run ./tools/ota keygen'")
	}
	println("OTA Check: fetching manifest")
	raw, err := fetchSmall(fetch, "latest/manifest.txt")
	if err != nil {
		return err
	}
	println("OTA Check: fetching signature")
	sigText, err := fetchSmall(fetch, "latest/manifest.sig")
	if err != nil {
		return err
	}
	sig, err := hex.DecodeString(strings.TrimSpace(string(sigText)))
	if err != nil || !ed25519.Verify(publicKey[:], raw, sig) {
		return errors.New("manifest signature is not valid")
	}
	m, err := parseManifest(raw)
	if err != nil {
		return err
	}
	// A new image must confirm itself before it may replace the other slot,
	// which is still the fallback.
	if err := Confirm(); err != nil {
		return err
	}
	s, _ := readState()
	if m.version <= current || m.version == s.rejected {
		return nil
	}
	return install(fetch, m, running^1, s)
}

func install(fetch Fetcher, m manifest, slot uint32, s bootState) error {
	base, name := uint32(slotA), "a"
	if slot == 1 {
		base, name = slotB, "b"
	}
	size := m.size[slot]
	fmt.Printf("ota: installing version %d (%d bytes) into slot %s\n", m.version, size, name)

	// Erase everything before downloading: an erase stalls the whole chip for
	// tens of milliseconds, which Wi-Fi traffic does not like.
	for off := uint32(0); off < size; off += sectorSize {
		if err := flashErase(base + off); err != nil {
			return err
		}
		time.Sleep(2 * time.Millisecond)
	}

	r, err := fetch(fmt.Sprintf("v%d/app-%s.bin", m.version, name))
	if err != nil {
		return err
	}
	defer r.Close()
	chunk := make([]byte, sectorSize)
	for off := uint32(0); off < size; {
		n := int(min(size-off, sectorSize))
		if _, err := io.ReadFull(r, chunk[:n]); err != nil {
			return fmt.Errorf("download stopped at %d: %w", off, err)
		}
		if err := flashWrite(base+off, chunk[:n]); err != nil {
			return err
		}
		off += uint32(n)
	}

	// Hash what is really in flash, not what arrived over the network.
	h := sha256.New()
	for off := uint32(0); off < size; off += sectorSize {
		n := min(size-off, sectorSize)
		if err := flashRead(base+off, chunk[:n]); err != nil {
			return err
		}
		h.Write(chunk[:n])
	}
	if !bytes.Equal(h.Sum(nil), m.sum[slot]) {
		return errors.New("downloaded image does not match the signed hash")
	}

	s.active, s.state, s.pending = slot, statePending, m.version
	if err := writeState(s); err != nil {
		return err
	}
	println("ota: installed, restarting")
	time.Sleep(200 * time.Millisecond)
	machine.CPUReset()
	return nil
}
