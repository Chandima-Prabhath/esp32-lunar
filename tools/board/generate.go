package main

import (
	"errors"
	"flag"
	"fmt"
	"os"
	"path/filepath"

	"esp32-wifi/internal/boardprofile"
)

func generateProfile(args []string) error {
	fs := flag.NewFlagSet("generate", flag.ContinueOnError)
	profilePath := fs.String("profile", "", "canonical firmware-profile.json (required)")
	goOut := fs.String("go-out", "ota/board_profile_esp32.go", "generated TinyGo identity source")
	cOut := fs.String("c-out", "bootloader/board_profile.h", "generated bootloader identity header")
	shOut := fs.String("sh-out", "", "generated shell flash layout variables (default: beside profile)")
	if err := fs.Parse(args); err != nil {
		return err
	}
	if *profilePath == "" {
		return errors.New("generate requires -profile")
	}
	if *shOut == "" {
		*shOut = filepath.Join(filepath.Dir(*profilePath), "flash-layout.env")
	}
	profile, err := boardprofile.Load(*profilePath)
	if err != nil {
		return err
	}
	if err := os.MkdirAll(filepath.Dir(*goOut), 0o755); err != nil {
		return err
	}
	if err := os.MkdirAll(filepath.Dir(*cOut), 0o755); err != nil {
		return err
	}
	if err := os.WriteFile(*goOut, profile.GoSource(), 0o644); err != nil {
		return err
	}
	if err := os.WriteFile(*cOut, profile.CHeader(), 0o644); err != nil {
		return err
	}
	if err := os.WriteFile(*shOut, profile.ShellEnv(), 0o644); err != nil {
		return err
	}
	fmt.Printf("Generated application, bootloader, and flash-script identity from %s\n", *profilePath)
	return nil
}
