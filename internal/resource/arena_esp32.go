//go:build esp32

package resource

import "tinygo.org/x/espradio"

func radioArenaStats() (used, capacity uint32) {
	return espradio.ArenaStats()
}
