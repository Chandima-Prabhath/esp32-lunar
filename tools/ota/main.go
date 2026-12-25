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
	"encoding/hex"
	"errors"
	"flag"
	"fmt"
	"hash/crc32"
	"os"
	"path/filepath"
	"strings"
)

// Keep in step with bootloader/layout.h and ota/layout.go.
const (
	slotA    = 0x11000
	slotB    = 0x201000
	slotSize = 0x1E0000
)

func main() {
	if len(os.Args) < 2 {
		fail(errors.New("usage: ota keygen|config|release|release-v2 [flags]"))
	}
	var err error
	switch os.Args[1] {
	case "keygen":
		err = keygen()
	case "config":
		err = config(os.Args[2:])
	case "release":
		err = release(os.Args[2:])
	case "release-v2":
		err = releaseV2(os.Args[2:])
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

// relocate turns an image that TinyGo built for flash offset 0x1000 into one
// that runs from the given slot.
func relocate(image []byte, dromSym uint32, slot uint32) ([]byte, error) {
	out := append([]byte(nil), image...)
	if len(out) < 24 || out[0] != 0xE9 {
		return nil, errors.New("not an ESP32 image")
	}
	off, patched := 24, false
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
		if dromSym >= addr && int(dromSym-addr)+4 <= n {
			p := out[off+int(dromSym-addr):]
			old := binary.LittleEndian.Uint32(p)
			if old&0xFFFF != 0 {
				return nil, fmt.Errorf("unexpected DROM address %#x: has TinyGo's image layout changed?", old)
			}
			// slot-0x1000 is a multiple of 64K, so pages stay aligned.
			binary.LittleEndian.PutUint32(p, old+slot-0x1000)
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
	copy(out[end:], hash[:])
	if len(out) > slotSize {
		return nil, fmt.Errorf("image is %d bytes, a slot holds %d", len(out), slotSize)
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

func release(args []string) error {
	fs := flag.NewFlagSet("release", flag.ExitOnError)
	bin := fs.String("bin", "", "TinyGo .bin output")
	elfPath := fs.String("elf", "", "TinyGo .elf output of the same build")
	version := fs.Uint("version", 0, "release number, higher than any before")
	dir := fs.String("o", "dist", "output directory")
	fs.Parse(args)

	image, err := os.ReadFile(*bin)
	if err != nil {
		return err
	}
	sym, err := symbol(*elfPath, "_drom_flash_addr")
	if err != nil {
		return err
	}
	if err := os.MkdirAll(*dir, 0o755); err != nil {
		return err
	}
	manifest := fmt.Sprintf("version=%d\n", *version)
	for _, s := range []struct {
		name string
		base uint32
	}{{"a", slotA}, {"b", slotB}} {
		out, err := relocate(image, sym, s.base)
		if err != nil {
			return err
		}
		if err := os.WriteFile(filepath.Join(*dir, "app-"+s.name+".bin"), out, 0o644); err != nil {
			return err
		}
		manifest += fmt.Sprintf("%s.size=%d\n%s.sha256=%x\n", s.name, len(out), s.name, sha256.Sum256(out))
	}
	if err := os.WriteFile(filepath.Join(*dir, "manifest.txt"), []byte(manifest), 0o644); err != nil {
		return err
	}
	// Without a key only unsigned files are made, enough for a USB flash.
	key := strings.TrimSpace(os.Getenv("OTA_PRIVATE_KEY"))
	if key == "" {
		fmt.Println("OTA_PRIVATE_KEY is not set: manifest not signed")
		return nil
	}
	seed, err := base64.StdEncoding.DecodeString(key)
	if err != nil || len(seed) != ed25519.SeedSize {
		return errors.New("OTA_PRIVATE_KEY is not valid")
	}
	priv := ed25519.NewKeyFromSeed(seed)
	// Refuse to publish a release the devices would reject.
	src, err := os.ReadFile("ota/pubkey.go")
	if err != nil {
		return err
	}
	var want strings.Builder
	for _, c := range priv.Public().(ed25519.PublicKey) {
		want.WriteString("0x" + hex.EncodeToString([]byte{c}) + ", ")
	}
	if !strings.Contains(string(src), "{"+strings.TrimSuffix(want.String(), ", ")+"}") {
		return errors.New("OTA_PRIVATE_KEY does not match ota/pubkey.go")
	}
	sig := ed25519.Sign(priv, []byte(manifest))
	return os.WriteFile(filepath.Join(*dir, "manifest.sig"), []byte(hex.EncodeToString(sig)), 0o644)
}
