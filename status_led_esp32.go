//go:build esp32

package main

import "machine"

// The classic prototype's board LED is only a development status indicator;
// it is not the Moon Lamp's LED driver.
func configureStatusLED() {
	machine.LED.Configure(machine.PinConfig{Mode: machine.PinOutput})
}

func setStatusLED(on bool) { machine.LED.Set(on) }
