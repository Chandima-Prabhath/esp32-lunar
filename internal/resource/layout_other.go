//go:build !esp32

package resource

func linkerMemoryLayout() memoryLayout { return memoryLayout{} }
