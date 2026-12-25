package main

// Keep a real flash-backed constant in the fixture so the S3 linker emits
// both IROM code and DROM data rather than only testing an empty ELF.
const message = "ESP32-S3 TinyGo OTA layout inspection fixture: flash-backed read-only data."

var result byte

//go:noinline
func consumeFlashData() byte {
	var sum byte
	for i := 0; i < len(message); i++ {
		sum += message[i]
	}
	return sum
}

func main() {
	result = consumeFlashData()
	for {
	}
}
