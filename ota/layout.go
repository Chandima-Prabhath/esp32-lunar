// Package ota implements A/B over-the-air updates for TinyGo on the classic ESP32.
package ota

import (
	"bytes"
	"encoding/binary"
	"errors"
	"hash/crc32"
	"strings"
)

// Flash layout constants are generated from the canonical board profile.
const (
	sectorSize = boardProfileSectorSize
	stateAddr  = boardProfileStateAddr
	configAddr = boardProfileConfigAddr
	slotA      = boardProfileSlotA
	slotB      = boardProfileSlotB
	slotSize   = boardProfileSlotSize
)

const (
	stateMagic          = 0x3254534C
	stateFormatVersion  = 2
	stateConfirmed      = 0
	statePending        = 1
	stateTrying         = 2
	stateLen            = 32
)

type bootState struct {
	seq, active, state, pending, rejected uint32
}

func (s bootState) encode() [stateLen]byte {
	var b [stateLen]byte
	binary.LittleEndian.PutUint32(b[0:4], stateMagic)
	binary.LittleEndian.PutUint16(b[4:6], stateFormatVersion)
	binary.LittleEndian.PutUint16(b[6:8], stateLen)
	binary.LittleEndian.PutUint32(b[8:12], s.seq)
	b[12] = byte(s.active)
	b[13] = byte(s.state)
	binary.LittleEndian.PutUint32(b[16:20], s.pending)
	binary.LittleEndian.PutUint32(b[20:24], s.rejected)
	binary.LittleEndian.PutUint32(b[28:32], crc32.ChecksumIEEE(b[:28]))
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
	if len(b) != stateLen ||
		binary.LittleEndian.Uint32(b[0:4]) != stateMagic ||
		binary.LittleEndian.Uint16(b[4:6]) != stateFormatVersion ||
		binary.LittleEndian.Uint16(b[6:8]) != stateLen ||
		b[14] != 0 || b[15] != 0 ||
		binary.LittleEndian.Uint32(b[24:28]) != 0 ||
		binary.LittleEndian.Uint32(b[28:32]) != crc32.ChecksumIEEE(b[:28]) ||
		b[12] > 1 || b[13] > stateTrying ||
		(b[13] != stateConfirmed && binary.LittleEndian.Uint32(b[16:20]) == 0) {
		return bootState{}, false
	}
	return bootState{
		seq: binary.LittleEndian.Uint32(b[8:12]),
		active: uint32(b[12]),
		state: uint32(b[13]),
		pending: binary.LittleEndian.Uint32(b[16:20]),
		rejected: binary.LittleEndian.Uint32(b[20:24]),
	}, true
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
