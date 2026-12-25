//go:build esp32s3

package ota

/*
#include <stdint.h>

// ESP32-S3 ROM/cache entry points are pinned to ESP-IDF v5.5's ROM linker map.
// Reads require both external-memory caches to be disabled; the autoload
// state returned by the ROM wrappers is restored exactly afterward.
#define ROM(ret, addr, ...) ((ret (*)(__VA_ARGS__))(uintptr_t)(addr))
#define ROM_READ ROM(int, 0x40000a20, uint32_t, uint32_t *, int32_t)
#define CACHE_DISABLE_I ROM(uint32_t, 0x4000186c, void)
#define CACHE_ENABLE_I ROM(void, 0x40001878, uint32_t)
#define CACHE_DISABLE_D ROM(uint32_t, 0x40001884, void)
#define CACHE_ENABLE_D ROM(void, 0x40001890, uint32_t)

static uint32_t ota_buf[1024];

__attribute__((section(".iram.ota"), noinline))
static int ota_flash_read(uint32_t address, uint32_t length) {
	if ((address & 3u) != 0u || (length & 3u) != 0u ||
	    length == 0u || length > sizeof(ota_buf))
		return -1;

	uint32_t icache_autoload = CACHE_DISABLE_I();
	uint32_t dcache_autoload = CACHE_DISABLE_D();
	int result = ROM_READ(address, ota_buf, (int32_t)length);
	CACHE_ENABLE_I(icache_autoload);
	CACHE_ENABLE_D(dcache_autoload);
	return result;
}

static uint8_t *ota_buffer(void) {
	return (uint8_t *)ota_buf;
}
*/
import "C"

import (
	"errors"
	"runtime/interrupt"
	"unsafe"
)

const s3FlashSectorSize = 4096

var errFlash = errors.New("ESP32-S3 flash read failed or destructive operation is disabled")

//go:linkname flashSafeEnter runtime.esp32s3EnterFlashSafeSection
func flashSafeEnter() (interrupt.State, bool)

//go:linkname flashSafeExit runtime.esp32s3ExitFlashSafeSection
func flashSafeExit(state interrupt.State, multicore bool)

func buffer() []byte {
	return unsafe.Slice((*byte)(unsafe.Pointer(C.ota_buffer())), s3FlashSectorSize)
}

func flashRead(addr uint32, p []byte) error {
	if len(p) == 0 {
		return nil
	}
	capacity := readS3FlashCapacityBytes()
	if capacity == 0 {
		return errFlash
	}

	buf := buffer()
	for len(p) > 0 {
		skip := addr & 3
		n := len(p)
		if limit := s3FlashSectorSize - int(skip); n > limit {
			n = limit
		}
		size := (skip + uint32(n) + 3) &^ 3
		readAddress := addr - skip
		if uint64(readAddress)+uint64(size) > uint64(capacity) {
			return errFlash
		}

		state, multicore := flashSafeEnter()
		result := C.ota_flash_read(C.uint32_t(readAddress), C.uint32_t(size))
		flashSafeExit(state, multicore)
		if result != 0 {
			return errFlash
		}

		copy(p[:n], buf[int(skip):int(skip)+n])
		p = p[n:]
		addr += uint32(n)
	}
	return nil
}

// Destructive S3 operations remain blocked until a production flash layout
// and a hardware-verified write-protection policy are approved.
func flashWrite(uint32, []byte) error { return errFlash }
func flashErase(uint32) error        { return errFlash }

// The relocated S3 DROM address is not yet sufficient to derive the image
// base independently of the linker payload offset. Refuse OTA slot selection.
func runningSlot() (uint32, bool) { return 0, false }
