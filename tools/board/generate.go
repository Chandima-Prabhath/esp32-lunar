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
	goOut := fs.String("go-out", "", "generated TinyGo identity source (default: platform-specific)")
	cOut := fs.String("c-out", "", "generated bootloader identity header (default: platform-specific)")
	shOut := fs.String("sh-out", "", "generated shell flash layout variables (default: beside profile)")
	if err := fs.Parse(args); err != nil {
		return err
	}
	if *profilePath == "" {
		return errors.New("generate requires -profile")
	}
	profile, err := boardprofile.Load(*profilePath)
	if err != nil {
		return err
	}
	if *goOut == "" {
		if profile.Platform == "esp32" {
			*goOut = "ota/board_profile_esp32.go"
		} else {
			*goOut = filepath.Join("build", "generated", profile.Platform, "board_profile.go")
		}
	}
	if *cOut == "" {
		if profile.Platform == "esp32" {
			*cOut = "bootloader/platform/esp32/board_profile.h"
		} else {
			*cOut = filepath.Join("bootloader", "platform", profile.Platform, "board_profile.h")
		}
	}
	if *shOut == "" {
		*shOut = filepath.Join(filepath.Dir(*profilePath), "flash-layout.env")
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
