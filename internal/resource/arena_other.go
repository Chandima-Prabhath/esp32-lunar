//go:build !esp32

package resource

func radioArenaStats() (used, capacity uint32) { return 0, 0 }
