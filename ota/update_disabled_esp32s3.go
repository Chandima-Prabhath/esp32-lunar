//go:build esp32s3

package ota

import "errors"

// S3 OTA is deliberately disabled until the application-side flash driver,
// runtime identity, and a physically verified product layout are complete.
// These APIs preserve the application interface without permitting flash I/O.

var errESP32S3OTADisabled = errors.New("ESP32-S3 OTA is disabled: flash backend and board layout are not validated")

func LoadConfig() (Config, error) { return Config{}, errESP32S3OTADisabled }
func SaveConfig(Config) error { return errESP32S3OTADisabled }
func Trying() bool { return false }
func Start() {}
func Confirm() error { return errESP32S3OTADisabled }
func Check(Fetcher, uint32) error { return errESP32S3OTADisabled }
