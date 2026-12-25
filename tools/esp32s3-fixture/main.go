package main

import (
	"machine"
	"runtime"

	"esp32-wifi/ota"
)

const message = "ESP32-S3 TinyGo OTA layout inspection fixture: flash-backed read-only data."

var result byte
var flashBuffer [4]byte

//go:noinline
func consumeFlashData() byte {
	var sum byte
	for i := 0; i < len(message); i++ {
		sum += message[i]
	}
	return sum
}

//go:noinline
func exerciseFlashAPI() {
	// Retain references to TinyGo's machine.Flash methods for linker
	// inspection. Do not execute these operations in the fixture.
	_, _ = machine.Flash.ReadAt(flashBuffer[:], 0)
	_, _ = machine.Flash.WriteAt(flashBuffer[:], 0)
	_ = machine.Flash.EraseBlocks(0, 1)
	_ = machine.Flash.Size()
}

// Keep the function reachable without invoking it.
var flashAPIFixture = exerciseFlashAPI

func main() {
	result = consumeFlashData()
	runtime.KeepAlive(flashAPIFixture)

	identity := ota.CurrentDeviceIdentity(0)
	println("S3 identity detected", "family", identity.MCUFamily,
		"variant", identity.MCUVariant, "revision", identity.MCURevision,
		"flash bytes", identity.FlashCapacityBytes)
	if identity.MCUFamily != 2 || identity.MCUVariant != 1 ||
		identity.MCURevision != 0 || identity.FlashCapacityBytes != 8*1024*1024 {
		println("ESP32-S3 runtime identity validation failed")
		for {
		}
	}

	println("ESP32-S3 runtime identity verified")

	var imageHeader [4]byte
	if err := ota.ReadFlashFixture(0x10000, imageHeader[:]); err != nil || imageHeader[0] != 0xE9 {
		println("ESP32-S3 raw flash read failed", err, imageHeader[0])
		for {
		}
	}
	println("ESP32-S3 raw flash read verified")
	println("ESP32-S3 TinyGo application reached main")
	for {
	}
}
