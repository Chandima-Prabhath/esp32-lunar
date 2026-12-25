package main

import "machine"

// Keep a real flash-backed constant in the fixture so the S3 linker emits
// both IROM code and DROM data rather than only testing an empty ELF.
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
	// Negative offsets are rejected by TinyGo's range checks before any
	// flash access. These calls retain the machine.Flash linker references
	// for build-time inspection without modifying flash if the fixture runs.
	_, _ = machine.Flash.ReadAt(flashBuffer[:], -1)
	_, _ = machine.Flash.WriteAt(flashBuffer[:], -1)
	_ = machine.Flash.EraseBlocks(-1, 1)
	_ = machine.Flash.Size()
}

func main() {
	result = consumeFlashData()
	exerciseFlashAPI()
	for {
	}
}
