// Command ota creates keys, device config and release files. It runs on your
// computer and in CI, with normal Go (not TinyGo).
package main

import (
	"crypto/ed25519"
	"crypto/rand"
	"crypto/sha256"
	"debug/elf"
	"encoding/base64"
	"encoding/binary"
	"errors"
	"flag"
	"fmt"
	"hash/crc32"
	"os"
	"strings"

	fwota "esp32-wifi/ota/v2"
)

func main() {
	if len(os.Args) < 2 {
		fail(errors.New("usage: ota keygen|config|release-v2 [flags]"))
	}
	var err error
	switch os.Args[1] {
	case "keygen":
		err = keygen()
	case "config":
		err = config(os.Args[2:])
	case "release-v2":
		err = releaseV2(os.Args[2:])
	case "release-rust-v2":
		err = releaseRustV2(os.Args[2:])
	default:
		err = errors.New("unknown command " + os.Args[1])
	}
	if err != nil {
		fail(err)
	}
}

func fail(err error) {
	fmt.Fprintln(os.Stderr, "ota:", err)
	os.Exit(1)
}

func keygen() error {
	const keyFile = "ota_private_key.txt"
	if _, err := os.Stat(keyFile); err == nil {
		return errors.New(keyFile + " already exists; a new key would lock out devices already flashed")
	}
	pub, priv, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		return err
	}
	seed := base64.StdEncoding.EncodeToString(priv.Seed())
	if err := os.WriteFile(keyFile, []byte(seed+"\n"), 0o600); err != nil {
		return err
	}
	var b strings.Builder
	for _, c := range pub {
		fmt.Fprintf(&b, "0x%02x, ", c)
	}
	src := "package ota\n\n// publicKey verifies releases. \"go run ./tools/ota keygen\" rewrites this file.\n" +
		"var publicKey = [32]byte{" + strings.TrimSuffix(b.String(), ", ") + "}\n"
	if err := os.WriteFile("ota/pubkey.go", []byte(src), 0o644); err != nil {
		return err
	}
	fmt.Println("Wrote ota/pubkey.go (commit it) and " + keyFile + " (keep it secret, back it up).")
	return nil
}

func config(args []string) error {
	fs := flag.NewFlagSet("config", flag.ExitOnError)
	url := fs.String("url", "", "update server, e.g. http://my-relay.example.workers.dev")
	out := fs.String("o", "config.bin", "output file")
	fs.Parse(args)
	ssid, password := os.Getenv("WIFI_SSID"), os.Getenv("WIFI_PASSWORD")
	if ssid == "" || *url == "" {
		return errors.New("set WIFI_SSID, WIFI_PASSWORD and -url")
	}
	if !strings.HasPrefix(*url, "http://") {
		return errors.New("-url must start with http:// (the board has no TLS)")
	}
	body := "ssid=" + ssid + "\npassword=" + password + "\nurl=" + *url + "\n"
	if len(body) > 1000 || strings.Count(body, "\n") != 3 {
		return errors.New("settings are too long or contain line breaks")
	}
	b := []byte("MLCF")
	b = binary.LittleEndian.AppendUint32(b, uint32(len(body)))
	b = append(b, body...)
	b = binary.LittleEndian.AppendUint32(b, crc32.ChecksumIEEE([]byte(body)))
	return os.WriteFile(*out, b, 0o600)
}

// relocate turns a TinyGo ESP32 image built for flash offset 0x1000 into
// an OTA-slot image. The OTA descriptor is inserted at byte offset 24 later,
// so this function also reserves enough space to keep the flash-mapped DROM
// payload 64 KiB aligned after that insertion.
func relocate(image []byte, dromSym uint32, slot, slotSize uint32) ([]byte, error) {
	if slot < 0x1000 {
		return nil, errors.New("OTA slot offset is below the TinyGo image base")
	}
	out := append([]byte(nil), image...)
	if len(out) < 24 || out[0] != 0xE9 {
		return nil, errors.New("not an ESP32 image")
	}

	const (
		esp32ImageFlashBase = uint64(0x1000)
		esp32MMUPageSize    = uint64(64 * 1024)
	)

	off, patched := 24, false
	var dromPadding uint64
	sum := byte(0xEF)
	for i := 0; i < int(out[1]); i++ {
		if off+8 > len(out) {
			return nil, errors.New("truncated image")
		}
		addr := binary.LittleEndian.Uint32(out[off:])
		n := int(binary.LittleEndian.Uint32(out[off+4:]))
		off += 8
		if n < 0 || off+n > len(out) {
			return nil, errors.New("truncated image")
		}
		if dromSym >= addr && uint64(dromSym-addr)+4 <= uint64(n) {
			if patched {
				return nil, errors.New("_drom_flash_addr appears in more than one image segment")
			}
			p := out[off+int(dromSym-addr):]
			old := binary.LittleEndian.Uint32(p)
			if old < uint32(esp32ImageFlashBase) || uint64(old)%esp32MMUPageSize != 0 {
				return nil, fmt.Errorf("unexpected DROM address %#x: expected a 64 KiB-aligned TinyGo image address", old)
			}

			// TinyGo lays DROM out on a 64 KiB boundary relative to the
			// original 0x1000 image base. OTA inserts a 128-byte descriptor
			// after the 24-byte ESP header, shifting every flash payload.
			// Move DROM to the next valid MMU page and insert matching
			// padding after the RAM-image hash below. IROM follows DROM
			// using the same page-count calculation in TinyGo startup.
			dromBeforePrefix := uint64(old) + uint64(slot) - esp32ImageFlashBase
			dromAfterPrefix := dromBeforePrefix + uint64(fwota.ImageDescriptorSize)
			alignedDROM := (dromAfterPrefix + esp32MMUPageSize - 1) &^ (esp32MMUPageSize - 1)
			if alignedDROM > uint64(^uint32(0)) {
				return nil, errors.New("relocated DROM address exceeds ESP32 flash address range")
			}
			dromPadding = alignedDROM - dromAfterPrefix
			binary.LittleEndian.PutUint32(p, uint32(alignedDROM))
			patched = true
		}
		for _, c := range out[off : off+n] {
			sum ^= c
		}
		off += n
	}
	if !patched {
		return nil, errors.New("_drom_flash_addr not found in the image")
	}

	end := (off + 16) &^ 15 // checksum is the last byte before end
	if end+32 > len(out) {
		return nil, errors.New("truncated image")
	}
	out[end-1] = sum
	hash := sha256.Sum256(out[:end])
	copy(out[end:end+32], hash[:])

	// Insert the alignment gap after the RAM image's checksum and SHA-256,
	// before TinyGo's already page-aligned DROM/IROM flash payloads. The OTA
	// descriptor is inserted before all segments by insertImageDescriptor.
	padding := int(dromPadding)
	if uint64(len(out))+dromPadding+uint64(fwota.ImageDescriptorSize) > uint64(slotSize) {
		return nil, fmt.Errorf("relocated image plus OTA descriptor and DROM alignment padding exceeds slot capacity %d", slotSize)
	}
	if padding != 0 {
		padded := make([]byte, len(out)+padding)
		hashEnd := end + 32
		copy(padded[:hashEnd], out[:hashEnd])
		copy(padded[hashEnd+padding:], out[hashEnd:])
		out = padded
	}
	return out, nil
}

func symbol(path, name string) (uint32, error) {
	f, err := elf.Open(path)
	if err != nil {
		return 0, err
	}
	defer f.Close()
	syms, err := f.Symbols()
	if err != nil {
		return 0, err
	}
	for _, s := range syms {
		if s.Name == name {
			return uint32(s.Value), nil
		}
	}
	return 0, errors.New("symbol not found: " + name)
}

