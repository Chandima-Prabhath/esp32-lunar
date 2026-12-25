//go:build esp32s3

package main

// The DevKitC-1's optional WS2812 is jumper-dependent and is not the Moon
// Lamp output. Keep the status LED inert until a verified indicator is chosen.
func configureStatusLED() {}
func setStatusLED(bool) {}
