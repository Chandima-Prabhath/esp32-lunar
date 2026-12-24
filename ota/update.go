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
	"machine/watchdog"
	"strconv"
	"time"
)

// Fetcher opens one file below the update URL, for example "latest/manifest.txt".
type Fetcher func(path string) (io.ReadCloser, error)

// How long a freshly installed image has to call Confirm.
const confirmTimeoutMillis = 120_000

func readState() (s bootState, sector int) {
	sector = -1
	var b [stateLen]byte
	for i := 0; i < 2; i++ {
		if flashRead(stateAddr+uint32(i)*sectorSize, b[:]) != nil {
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
	return encoded := s.encode()
	return flashWrite(addr, encoded[:])
}

// LoadConfig reads the Wi-Fi and server settings from flash.
func LoadConfig() (Config, error) {
	var b [1024]byte
	if err := flashRead(configAddr, b[:]); err != nil {
		return Config{}, err
	}
	return decodeConfig(b[:])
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
	sum     [2][sha256.Size]byte
}

var errMetadataTooLarge = errors.New("OTA metadata exceeds its fixed buffer")

// fetchSmall reads a complete, bounded metadata response into caller-owned
// storage. It rejects truncation and oversized responses without ReadAll,
// LimitReader, or an intermediate allocation.
func fetchSmall(fetch Fetcher, path string, dst []byte) (n int, err error) {
	r, err := fetch(path)
	if err != nil {
		return 0, err
	}
	defer func() {
		if closeErr := r.Close(); err == nil {
			err = closeErr
		}
	}()
	for n < len(dst) {
		nr, readErr := r.Read(dst[n:])
		n += nr
		if readErr == io.EOF {
			return n, nil
		}
		if readErr != nil {
			return n, readErr
		}
		if nr == 0 {
			return n, io.ErrNoProgress
		}
	}
	var extra [1]byte
	nr, readErr := r.Read(extra[:])
	if nr != 0 {
		return n, errMetadataTooLarge
	}
	if readErr == io.EOF {
		return n, nil
	}
	if readErr != nil {
		return n, readErr
	}
	return n, io.ErrNoProgress
}

func parseUint32(b []byte) (uint32, bool) {
	if len(b) == 0 {
		return 0, false
	}
	var n uint32
	for _, c := range b {
		if c < '0' || c > '9' {
			return 0, false
		}
		d := uint32(c - '0')
		if n > (^uint32(0)-d)/10 {
			return 0, false
		}
		n = n*10 + d
	}
	return n, true
}

// parseManifest parses the five-field release format in-place. The format is
// deliberately strict: unknown, duplicate, missing, malformed, or oversized
// fields are rejected before any firmware is installed.
func parseManifest(b []byte) (m manifest, err error) {
	const (
		seenVersion = 1 << iota
		seenASize
		seenAHash
		seenBSize
		seenBHash
		allFields = seenVersion | seenASize | seenAHash | seenBSize | seenBHash
	)
	var seen uint8
	for len(b) > 0 {
		line := b
		if i := bytes.IndexByte(b, '\n'); i >= 0 {
			line, b = b[:i], b[i+1:]
		} else {
			b = nil
		}
		line = bytes.TrimSuffix(line, []byte{'\r'})
		if len(line) == 0 {
			continue
		}
		eq := bytes.IndexByte(line, '=')
		if eq <= 0 || eq == len(line)-1 {
			return manifest{}, errors.New("bad manifest")
		}
		key, value := line[:eq], line[eq+1:]
		var bit uint8
		switch {
		case bytes.Equal(key, []byte("version")):
			bit = seenVersion
			m.version, _ = parseUint32(value)
			if _, ok := parseUint32(value); !ok {
				return manifest{}, errors.New("bad manifest version")
			}
		case bytes.Equal(key, []byte("a.size")):
			bit = seenASize
			m.size[0], _ = parseUint32(value)
			if _, ok := parseUint32(value); !ok {
				return manifest{}, errors.New("bad manifest size")
			}
		case bytes.Equal(key, []byte("a.sha256")):
			bit = seenAHash
			if len(value) != sha256.Size*2 {
				return manifest{}, errors.New("bad manifest hash")
			}
			if _, e := hex.Decode(m.sum[0][:], value); e != nil {
				return manifest{}, errors.New("bad manifest hash")
			}
		case bytes.Equal(key, []byte("b.size")):
			bit = seenBSize
			m.size[1], _ = parseUint32(value)
			if _, ok := parseUint32(value); !ok {
				return manifest{}, errors.New("bad manifest size")
			}
		case bytes.Equal(key, []byte("b.sha256")):
			bit = seenBHash
			if len(value) != sha256.Size*2 {
				return manifest{}, errors.New("bad manifest hash")
			}
			if _, e := hex.Decode(m.sum[1][:], value); e != nil {
				return manifest{}, errors.New("bad manifest hash")
			}
		default:
			return manifest{}, errors.New("unknown manifest field")
		}
		if seen&bit != 0 {
			return manifest{}, errors.New("duplicate manifest field")
		}
		seen |= bit
	}
	if seen != allFields || m.size[0] == 0 || m.size[1] == 0 ||
		m.size[0] > slotSize || m.size[1] > slotSize {
		return manifest{}, errors.New("incomplete or invalid manifest")
	}
	return m, nil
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
	var rawBuf [256]byte
	rawLen, err := fetchSmall(fetch, "latest/manifest.txt", rawBuf[:])
	if err != nil {
		return err
	}
	var sigText [130]byte
	sigLen, err := fetchSmall(fetch, "latest/manifest.sig", sigText[:])
	if err != nil {
		return err
	}
	sigBytes := sigText[:sigLen]
	for len(sigBytes) > 0 {
		c := sigBytes[len(sigBytes)-1]
		if c != ' ' && c != '\t' && c != '\r' && c != '\n' {
			break
		}
		sigBytes = sigBytes[:len(sigBytes)-1]
	}
	for len(sigBytes) > 0 {
		c := sigBytes[0]
		if c != ' ' && c != '\t' && c != '\r' && c != '\n' {
			break
		}
		sigBytes = sigBytes[1:]
	}
	var sig [ed25519.SignatureSize]byte
	if len(sigBytes) != ed25519.SignatureSize*2 {
		return errors.New("manifest signature has an invalid length")
	}
	if _, err := hex.Decode(sig[:], sigBytes); err != nil ||
		!ed25519.Verify(publicKey[:], rawBuf[:rawLen], sig[:]) {
		return errors.New("manifest signature is not valid")
	}
	m, err := parseManifest(rawBuf[:rawLen])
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
	// Reuse the flash driver's aligned 4 KiB staging buffer for network input
	// and flash readback; allocating a second sector-sized buffer is wasteful.
	chunk := buffer()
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
