// Command ota contains host-side tools for signing Rust OTA v2 releases.
package main

import (
	"crypto/ed25519"
	"crypto/rand"
	"encoding/base64"
	"errors"
	"fmt"
	"os"
	"strings"
)

func main() {
	if len(os.Args) < 2 {
		fail(errors.New("usage: ota keygen|release-rust-v2 [flags]"))
	}
	var err error
	switch os.Args[1] {
	case "keygen":
		err = keygen()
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
		return errors.New(keyFile + " already exists; replacing it would lock out devices")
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
	src := "package ota\n\n// Public key used by Rust OTA v2 release tooling.\nvar publicKey = [32]byte{" + strings.TrimSuffix(b.String(), ", ") + "}\n"
	if err := os.WriteFile("ota/pubkey.go", []byte(src), 0o644); err != nil {
		return err
	}
	fmt.Println("Wrote ota/pubkey.go (commit it) and ota_private_key.txt (keep it secret and backed up).")
	return nil
}
