// Package ota implements A/B over-the-air updates for TinyGo on the classic ESP32.
package ota

import (
	"bytes"
	"encoding/binary"
	"errors"
	"hash/crc32"
	"strings"
)

// Flash layout. Keep in step with bootloader/layout.h and tools/ota/main.go.
const (
	sectorSize = 0x1000
	stateAddr  = 0x8000 // two sectors
	configAddr = 0xA000
	slotA      = 0x11000
	slotB      = 0x201000
	slotSize   = 0x1E0000
)

const (
	stateMagic     = 0x31415453
	stateConfirmed = 0
	statePending   = 1
	stateTrying    = 2
	stateLen       = 32
)

type bootState struct {
	seq, active, state, pending, rejected uint32
}

func (s bootState) encode() [stateLen]byte {
	var b [stateLen]byte
	for i, v := range [...]uint32{stateMagic, s.seq, s.active, s.state, s.pending, s.rejected, 0} {
		binary.LittleEndian.PutUint32(b[i*4:], v)
	}
	binary.LittleEndian.PutUint32(b[28:], crc32.ChecksumIEEE(b[:28]))
	return b
}

func equalBytesString(b []byte, s string) bool {
	if len(b) != len(s) {
		return false
	}
	for i := range b {
		if b[i] != s[i] {
			return false
		}
	}
	return true
}

func decodeState(b []byte) (bootState, bool) {
	if len(b) < stateLen {
		return bootState{}, false
	}
	u := func(i int) uint32 { return binary.LittleEndian.Uint32(b[i*4:]) }
	if u(0) != stateMagic || u(7) != crc32.ChecksumIEEE(b[:28]) {
		return bootState{}, false
	}
	return bootState{seq: u(1), active: u(2), state: u(3), pending: u(4), rejected: u(5)}, true
}

// Config is stored in its own flash sector, so that no secrets are ever part of
// a firmware image and updates do not touch it.
type Config struct {
	SSID, Password, URL string
}

var errNoConfig = errors.New("no config in flash: see README, 'Store your Wi-Fi details'")

func decodeConfig(b []byte) (Config, error) {
	var c Config
	if len(b) < 12 || !equalBytesString(b[:4], "MLCF") {
		return c, errNoConfig
	}
	n := binary.LittleEndian.Uint32(b[4:])
	if n > uint32(len(b)-12) || crc32.ChecksumIEEE(b[8:8+n]) != binary.LittleEndian.Uint32(b[8+n:]) {
		return c, errNoConfig
	}
	const (
		hasSSID = 1 << iota
		hasPassword
		hasURL
	)
	var seen uint8
	body := b[8 : 8+n]
	for len(body) > 0 {
		line := body
		if i := bytes.IndexByte(body, '\n'); i >= 0 {
			line, body = body[:i], body[i+1:]
		} else {
			body = nil
		}
		if len(line) == 0 {
			continue
		}
		eq := bytes.IndexByte(line, '=')
		if eq < 0 {
			return Config{}, errNoConfig
		}
		key, value := line[:eq], line[eq+1:]
		var bit uint8
		switch {
		case equalBytesString(key, "ssid"):
			bit = hasSSID
			c.SSID = string(value)
		case equalBytesString(key, "password"):
			bit = hasPassword
			c.Password = string(value)
		case equalBytesString(key, "url"):
			bit = hasURL
			c.URL = strings.TrimRight(string(value), "/")
		default:
			return Config{}, errNoConfig
		}
		if seen&bit != 0 {
			return Config{}, errNoConfig
		}
		seen |= bit
	}
	if seen != hasSSID|hasPassword|hasURL || c.SSID == "" || c.URL == "" {
		return Config{}, errNoConfig
	}
	return c, nil
}

const maxConfigLen = 1000

func encodeConfig(c Config) ([]byte, error) {
	for _, v := range []string{c.SSID, c.Password, c.URL} {
		if strings.ContainsAny(v, "\r\n") {
			return nil, errors.New("settings must not contain line breaks")
		}
	}
	body := "ssid=" + c.SSID + "\npassword=" + c.Password + "\nurl=" + c.URL + "\n"
	if len(body) > maxConfigLen {
		return nil, errors.New("settings are too long")
	}
	b := []byte("MLCF")
	b = binary.LittleEndian.AppendUint32(b, uint32(len(body)))
	b = append(b, body...)
	return binary.LittleEndian.AppendUint32(b, crc32.ChecksumIEEE([]byte(body))), nil
}
