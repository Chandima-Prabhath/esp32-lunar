//go:build esp32

package ota

import (
	"bytes"
	"crypto/sha256"
	"device/esp"
	"errors"
	"fmt"
	"io"
	"machine"
	"machine/watchdog"
	"time"

	fwota "esp32-wifi/ota/v2"
)

// How long a freshly installed image has to call Confirm.
const confirmTimeoutMillis = 120_000

func readState() (s bootState, sector int) {
	sector = -1
	var b [stateLen]byte
	for i := 0; i < 2; i++ {
		if flashRead(stateAddr+uint32(i)*sectorSize, b[:]) != nil {
			continue
		}
		if r, ok := decodeState(b[:]); ok && (sector < 0 || r.seq > s.seq) {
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
	encoded := s.encode()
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
	running, ok := runningSlot()
	if !ok {
		return false
	}
	s, _ := readState()
	return s.state == stateTrying && s.active == running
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
		if running, ok := runningSlot(); ok && running == s.active {
			println("ota: trying new firmware")
			watchdog.Configure(watchdog.Config{TimeoutMillis: confirmTimeoutMillis})
			watchdog.Start()
		} else {
			println("ota: running fallback image after failed candidate boot")
		}
	}
}

// Confirm marks the running image as good. Call it once the program has shown
// that it works, at the least that it can reach the update server.
func Confirm() error {
	s, _ := readState()
	if s.state != stateTrying && s.state != statePending {
		return nil
	}
	running, ok := runningSlot()
	if !ok {
		return errors.New("cannot determine running slot; refusing OTA confirmation")
	}
	if s.state == statePending && running == s.active {
		return errors.New("bootloader did not enter trying state; refusing OTA confirmation")
	}
	s.state = stateConfirmed
	if running != s.active {
		// The bootloader could not load the candidate and fell back.
		s.active, s.rejected = running, s.pending
	}
	if err := writeState(s); err != nil {
		return err
	}
	// Stop the watchdog that Start armed (TIMG1 MWDT).
	esp.TIMG1.WDTWPROTECT.Set(0x50D83AA1)
	esp.TIMG1.WDTCONFIG0.Set(0)
	esp.TIMG1.WDTWPROTECT.Set(0)
	if s.rejected == s.pending && s.pending != 0 {
		println("ota: fallback confirmed; rejected version", s.rejected)
	} else {
		println("ota: new firmware confirmed")
	}
	return nil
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
	if publicKey == [32]byte{} {
		return errors.New("no update key built in: run 'go run ./tools/ota keygen'")
	}

	identity := deviceIdentity(current)
	metadataPath := "latest/metadata.bin"
	if identity.ReleaseChannel == fwota.ChannelDevelopment {
		metadataPath = "dev/latest/metadata.bin"
	}
	println("OTA: fetching OTA v2 metadata")
	var metadata [fwota.MetadataSize]byte
	metadataLen, err := fetchSmall(fetch, metadataPath, metadata[:])
	if err != nil {
		return err
	}
	if metadataLen != fwota.MetadataSize {
		return fwota.ErrMalformed
	}
	release, signature, err := fwota.ParseMetadata(metadata[:])
	if err != nil {
		return err
	}
	payload, err := fwota.SigningPayload(release)
	if err != nil {
		return err
	}
	println("OTA: verifying release signature")
	if !verifyReleaseSignature(&publicKey, payload[:], &signature) {
		return errors.New("OTA v2 release signature is not valid")
	}

	// A trial image that can fetch and authenticate signed release metadata has
	// passed its network-startup health check. Confirm it before considering a
	// subsequent update, preserving the current confirmed slot as fallback.
	if err := Confirm(); err != nil {
		return err
	}
	state, _ := readState()
	if release.FirmwareVersion == state.rejected {
		return nil
	}
	if err := fwota.CheckCompatibility(release, identity); err != nil {
		if errors.Is(err, fwota.ErrNotNewer) {
			return nil
		}
		return err
	}
	return installV2(fetch, release, running^1, state)
}

type slotFlashReader struct {
	base uint32
}

func (r slotFlashReader) ReadAt(p []byte, offset int64) (int, error) {
	if offset < 0 || uint64(offset) > uint64(slotSize) ||
		uint64(len(p)) > uint64(slotSize)-uint64(offset) {
		return 0, io.EOF
	}
	if len(p) == 0 {
		return 0, nil
	}
	if err := flashRead(r.base+uint32(offset), p); err != nil {
		return 0, err
	}
	return len(p), nil
}

func installV2(fetch Fetcher, release fwota.Descriptor, slot uint32, state bootState) error {
	if slot > 1 {
		return errors.New("invalid OTA target slot")
	}
	base, name := uint32(slotA), "a"
	if slot == 1 {
		base, name = slotB, "b"
	}
	size := release.ImageSize[slot]
	if size == 0 || size > slotSize {
		return errors.New("signed image size exceeds OTA slot")
	}
	fmt.Printf("ota: preparing OTA v2 version %d (%d bytes) for slot %s\n",
		release.FirmwareVersion, size, name)

	tagPrefix := "v"
	if release.ReleaseChannel == fwota.ChannelDevelopment {
		tagPrefix = "dev-v"
	}
	response, err := fetch(fmt.Sprintf("%s%d/app-%s.bin", tagPrefix, release.FirmwareVersion, name))
	if err != nil {
		return err
	}
	closed := false
	defer func() {
		if !closed {
			_ = response.Close()
		}
	}()
	if size < fwota.ImagePrefixSize {
		return errors.New("signed image is too small for its compatibility descriptor")
	}
	var prefix [fwota.ImagePrefixSize]byte
	if _, err := io.ReadFull(response, prefix[:]); err != nil {
		return fmt.Errorf("download stopped before image descriptor: %w", err)
	}
	imageDescriptor, err := fwota.ValidateESP32ImagePrefix(prefix[:], size)
	if err != nil {
		return fmt.Errorf("image compatibility prefix: %w", err)
	}
	if err := fwota.MatchImageDescriptor(release, imageDescriptor, slot); err != nil {
		return err
	}

	// The signed metadata and the image's own target descriptor have both been
	// checked before erasing the inactive slot.
	for offset := uint32(0); offset < size; offset += sectorSize {
		if err := flashErase(base + offset); err != nil {
			return err
		}
		time.Sleep(2 * time.Millisecond)
	}
	if err := flashWrite(base, prefix[:]); err != nil {
		return err
	}
	chunk := buffer()
	for offset := uint32(len(prefix)); offset < size; {
		n := int(min(size-offset, sectorSize))
		if _, err := io.ReadFull(response, chunk[:n]); err != nil {
			return fmt.Errorf("download stopped at %d: %w", offset, err)
		}
		if err := flashWrite(base+offset, chunk[:n]); err != nil {
			return err
		}
		offset += uint32(n)
	}
	var extra [1]byte
	if n, readErr := response.Read(extra[:]); n != 0 || readErr != io.EOF {
		if readErr != nil && readErr != io.EOF {
			return readErr
		}
		return errors.New("OTA image has trailing data beyond its signed length")
	}
	if err := response.Close(); err != nil {
		return err
	}
	closed = true

	// Hash the bytes read back from flash, not the network stream.
	hash := sha256.New()
	for offset := uint32(0); offset < size; offset += sectorSize {
		n := min(size-offset, sectorSize)
		if err := flashRead(base+offset, chunk[:n]); err != nil {
			return err
		}
		_, _ = hash.Write(chunk[:n])
	}
	var digest [sha256.Size]byte
	hash.Sum(digest[:0])
	if !bytes.Equal(digest[:], release.ImageSHA256[slot][:]) {
		return errors.New("installed image does not match the signed SHA-256")
	}

	imageDescriptor, err = fwota.ValidateESP32Image(slotFlashReader{base: base}, size)
	if err != nil {
		return err
	}
	if err := fwota.MatchImageDescriptor(release, imageDescriptor, slot); err != nil {
		return err
	}

	state.active, state.state, state.pending = slot, statePending, release.FirmwareVersion
	if err := writeState(state); err != nil {
		return err
	}
	println("ota: OTA v2 image installed and validated; restarting")
	time.Sleep(200 * time.Millisecond)
	machine.CPUReset()
	return nil
}
