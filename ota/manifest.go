package ota

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"errors"
)

type manifest struct {
	version uint32
	size    [2]uint32
	sum     [2][sha256.Size]byte
}

// parseUint32 parses decimal digits without strconv's string conversion.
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
		if len(line) > 0 && line[len(line)-1] == '\r' {
			line = line[:len(line)-1]
		}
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
			var ok bool
			m.version, ok = parseUint32(value)
			if !ok || m.version == 0 {
				return manifest{}, errors.New("bad manifest version")
			}
		case bytes.Equal(key, []byte("a.size")):
			bit = seenASize
			var ok bool
			m.size[0], ok = parseUint32(value)
			if !ok {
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
			var ok bool
			m.size[1], ok = parseUint32(value)
			if !ok {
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
