package main

import (
	"machine"
	"runtime"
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
	println("ESP32-S3 TinyGo application reached main")
	for {
	}
}
