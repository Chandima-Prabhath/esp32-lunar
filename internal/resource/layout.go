package resource

// memoryLayout reports linker-reserved regions that sit outside the radio
// allocator's accounting. Zero values mean the current target does not expose
// this layout through the classic ESP32 linker script.
type memoryLayout struct {
	heapRegionBytes          uint32
	staticBSSBytes           uint32
	staticDataBytes          uint32
	wifiBSSBytes              uint32
	radioPrefixReservedBytes uint32
	radioArenaRegionBytes    uint32
}
