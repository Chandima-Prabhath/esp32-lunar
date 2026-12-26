// Package resource reports TinyGo heap, linker memory layout, and radio arena
// measurements at lifecycle boundaries.
package resource

import "runtime"

var (
	reportSamples uint32
	peakHeapAlloc uint64
	minHeapIdle   uint64
	peakHeapItems uint64
)

// Report emits allocator counters without forcing a collection. Callers that
// need post-GC measurements should explicitly collect before calling Report.
// Watermarks are the extrema observed at report checkpoints during this boot;
// they are not allocator-maintained all-time high-water marks.
func Report(stage string) {
	var stats runtime.MemStats
	runtime.ReadMemStats(&stats)
	arenaUsed, arenaCapacity := radioArenaStats()
	layout := linkerMemoryLayout()

	if reportSamples == 0 || stats.HeapIdle < minHeapIdle {
		minHeapIdle = stats.HeapIdle
	}
	if stats.Alloc > peakHeapAlloc {
		peakHeapAlloc = stats.Alloc
	}
	if stats.HeapObjects > peakHeapItems {
		peakHeapItems = stats.HeapObjects
	}
	reportSamples++

	println("RESOURCE", stage,
		"heap_alloc", stats.Alloc,
		"heap_sys", stats.HeapSys,
		"heap_inuse", stats.HeapInuse,
		"heap_idle", stats.HeapIdle,
		"heap_released", stats.HeapReleased,
		"heap_region_bytes", layout.heapRegionBytes,
		"heap_alloc_peak_observed", peakHeapAlloc,
		"heap_idle_min_observed", minHeapIdle,
		"heap_objects_peak_observed", peakHeapItems,
		"resource_samples", reportSamples,
		"static_bss_bytes", layout.staticBSSBytes,
		"static_data_bytes", layout.staticDataBytes,
		"wifi_bss_bytes", layout.wifiBSSBytes,
		"radio_prefix_reserved_bytes", layout.radioPrefixReservedBytes,
		"radio_arena_region_bytes", layout.radioArenaRegionBytes,
		"gc_sys", stats.GCSys,
		"objects", stats.HeapObjects,
		"total_alloc", stats.TotalAlloc,
		"mallocs", stats.Mallocs,
		"frees", stats.Frees,
		"gc", stats.NumGC,
		"radio_arena_used", arenaUsed,
		"radio_arena_capacity", arenaCapacity)
}
