// Package resource reports the TinyGo heap and radio arena at lifecycle boundaries.
package resource

import "runtime"

// Report emits allocator counters without forcing a collection. Callers that
// need post-GC measurements should explicitly collect before calling Report.
func Report(stage string) {
	var stats runtime.MemStats
	runtime.ReadMemStats(&stats)
	arenaUsed, arenaCapacity := radioArenaStats()
	println("RESOURCE", stage,
		"heap_alloc", stats.Alloc,
		"heap_sys", stats.HeapSys,
		"heap_inuse", stats.HeapInuse,
		"heap_idle", stats.HeapIdle,
		"heap_released", stats.HeapReleased,
		"gc_sys", stats.GCSys,
		"objects", stats.HeapObjects,
		"total_alloc", stats.TotalAlloc,
		"mallocs", stats.Mallocs,
		"frees", stats.Frees,
		"gc", stats.NumGC,
		"radio_arena_used", arenaUsed,
		"radio_arena_capacity", arenaCapacity)
}
