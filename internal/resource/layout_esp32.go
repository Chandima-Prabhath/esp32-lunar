//go:build esp32

package resource

import "unsafe"

// These symbols are defined by TinyGo's targets/esp32.ld. They describe the
// actual linker layout, not a guessed ESP-IDF heap configuration.
//go:extern _heap_start
var linkerHeapStart [0]byte

//go:extern _heap_end
var linkerHeapEnd [0]byte

//go:extern _sbss
var linkerBSSStart [0]byte

//go:extern _ebss
var linkerBSSEnd [0]byte

//go:extern _sdata
var linkerDataStart [0]byte

//go:extern _edata
var linkerDataEnd [0]byte

//go:extern _wifi_bss_start
var linkerWiFiBSSStart [0]byte

//go:extern _wifi_bss_end
var linkerWiFiBSSEnd [0]byte

//go:extern _arena_start
var linkerArenaStart [0]byte

//go:extern _arena_end
var linkerArenaEnd [0]byte

const dram1Start = uintptr(0x3FFF0000)

func linkerMemoryLayout() memoryLayout {
	heapStart := uintptr(unsafe.Pointer(&linkerHeapStart))
	heapEnd := uintptr(unsafe.Pointer(&linkerHeapEnd))
	bssStart := uintptr(unsafe.Pointer(&linkerBSSStart))
	bssEnd := uintptr(unsafe.Pointer(&linkerBSSEnd))
	dataStart := uintptr(unsafe.Pointer(&linkerDataStart))
	dataEnd := uintptr(unsafe.Pointer(&linkerDataEnd))
	wifiBSSStart := uintptr(unsafe.Pointer(&linkerWiFiBSSStart))
	wifiBSSEnd := uintptr(unsafe.Pointer(&linkerWiFiBSSEnd))
	arenaStart := uintptr(unsafe.Pointer(&linkerArenaStart))
	arenaEnd := uintptr(unsafe.Pointer(&linkerArenaEnd))

	return memoryLayout{
		heapRegionBytes:          addressSpan(heapStart, heapEnd),
		staticBSSBytes:           addressSpan(bssStart, bssEnd),
		staticDataBytes:          addressSpan(dataStart, dataEnd),
		wifiBSSBytes:              addressSpan(wifiBSSStart, wifiBSSEnd),
		radioPrefixReservedBytes: addressSpan(dram1Start, arenaStart),
		radioArenaRegionBytes:    addressSpan(arenaStart, arenaEnd),
	}
}

func addressSpan(start, end uintptr) uint32 {
	if end < start {
		return 0
	}
	return uint32(end - start)
}
