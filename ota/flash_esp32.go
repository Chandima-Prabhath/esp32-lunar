//go:build esp32

package ota

/*
#include <stdint.h>

// TinyGo has no flash driver for the classic ESP32, so this calls the mask ROM.
// While the SPI flash is busy the cache must be off, which means this code must
// run from IRAM (.iram1) with interrupts disabled and touch only internal RAM.
#define ROM(ret, addr, ...) ((ret (*)(__VA_ARGS__))(addr))
#define ROM_READ ROM(int, 0x40062ed8, uint32_t, uint32_t *, int32_t)
#define ROM_WRITE ROM(int, 0x40062d50, uint32_t, const uint32_t *, int32_t)
#define ROM_ERASE ROM(int, 0x40062ccc, uint32_t)
#define CACHE_DISABLE ROM(void, 0x40009ab8, int)
#define CACHE_FLUSH ROM(void, 0x40009a14, int)
#define CACHE_ENABLE ROM(void, 0x40009a84, int)

static uint32_t ota_buf[1024];

__attribute__((section(".iram1.ota"), noinline))
static int ota_flash_op(int op, uint32_t addr, uint32_t len) {
	// The chip size the ROM routines check against (g_rom_flashchip.chip_size).
	*(volatile uint32_t *)0x3ffae274 = 0x400000;

	uint32_t ps;
	__asm__ volatile("rsil %0, 15" : "=a"(ps));
	CACHE_DISABLE(0);
	int res;
	if (op == 0)
		res = ROM_READ(addr, ota_buf, len);
	else if (op == 1)
		res = ROM_WRITE(addr, ota_buf, len);
	else
		res = ROM_ERASE(addr / 4096);
	CACHE_FLUSH(0);
	CACHE_ENABLE(0);
	__asm__ volatile("wsr.ps %0; rsync" : : "a"(ps));
	return res;
}

// ESP32 wafer revision: major*100 + minor, following ESP-IDF's eFuse
// revision encoding. These are read-only eFuse/system registers.
static uint32_t ota_chip_revision(void) {
	uint32_t word3 = *(volatile uint32_t *)0x3FF5A00C;
	uint32_t word5 = *(volatile uint32_t *)0x3FF5A014;
	uint32_t syscon_date = *(volatile uint32_t *)0x3FF6607C;
	uint32_t rev_bits = (((syscon_date >> 31) & 1) << 2) |
		(((word5 >> 20) & 1) << 1) | ((word3 >> 15) & 1);
	uint32_t major = 0;
	switch (rev_bits) {
	case 0: major = 0; break;
	case 1: major = 1; break;
	case 3: major = 2; break;
	case 7: major = 3; break;
	default: return 0; // Unknown eFuse encoding: fail closed.
	}
	return major * 100 + ((word5 >> 24) & 3);
}

// The current board profile maps package ID 1 to ESP32-D0WD-V3.
// Unknown package IDs intentionally map to an unsupported variant.
static uint32_t ota_chip_variant(void) {
	uint32_t word3 = *(volatile uint32_t *)0x3FF5A00C;
	uint32_t package_id = (word3 >> 9) & 7;
	return package_id == 1 ? 1 : 0;
}

static uint8_t *ota_buffer(void) { return (uint8_t *)ota_buf; }
*/
import "C"

import (
	"errors"
	"unsafe"
)

const flashEnd = 0x400000

var errFlash = errors.New("flash operation failed")

//go:extern _drom_flash_addr
var dromFlashAddr uint32

// runningSlot reports the slot this program was started from.
func runningSlot() (uint32, bool) {
	// The packaging tool moves this address along with the image.
	switch a := uint32(dromFlashAddr); {
	case a >= slotA && a < slotA+slotSize:
		return 0, true
	case a >= slotB && a < slotB+slotSize:
		return 1, true
	}
	return 0, false // flashed directly with "tinygo flash": no bootloader
}

func detectedMCURevision() uint16 {
	return uint16(C.ota_chip_revision())
}

func detectedMCUVariant() uint16 {
	return uint16(C.ota_chip_variant())
}

func buffer() []byte {
	return unsafe.Slice((*byte)(unsafe.Pointer(C.ota_buffer())), sectorSize)
}

func flashRead(addr uint32, p []byte) error {
	buf := buffer()
	for len(p) > 0 {
		skip := addr & 3
		n := min(len(p), sectorSize-int(skip))
		size := (skip + uint32(n) + 3) &^ 3
		if addr+uint32(n) > flashEnd || C.ota_flash_op(0, C.uint32_t(addr-skip), C.uint32_t(size)) != 0 {
			return errFlash
		}
		copy(p[:n], buf[skip:])
		p, addr = p[n:], addr+uint32(n)
	}
	return nil
}

// flashWrite programs erased flash. addr must be a multiple of 4.
func flashWrite(addr uint32, p []byte) error {
	if addr&3 != 0 || addr < stateAddr || addr+uint32(len(p)) > flashEnd {
		return errFlash
	}
	buf := buffer()
	for len(p) > 0 {
		n := copy(buf, p)
		size := (n + 3) &^ 3
		for i := n; i < size; i++ {
			buf[i] = 0xff
		}
		if C.ota_flash_op(1, C.uint32_t(addr), C.uint32_t(size)) != 0 {
			return errFlash
		}
		p, addr = p[n:], addr+uint32(n)
	}
	return nil
}

// flashErase erases the sector at addr. The bootloader is never writable.
func flashErase(addr uint32) error {
	if addr%sectorSize != 0 || addr < stateAddr || addr >= flashEnd ||
		C.ota_flash_op(2, C.uint32_t(addr), 0) != 0 {
		return errFlash
	}
	return nil
}
