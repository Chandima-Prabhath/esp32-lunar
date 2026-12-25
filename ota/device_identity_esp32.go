//go:build esp32

package ota

import fwota "esp32-wifi/ota/v2"

// deviceIdentity combines the generated development board profile with
// read-only runtime silicon identity. The 4 MiB flash value is the verified
// capacity of this prototype board; production profiles must supply their
// own capacity and runtime detection implementation.
func deviceIdentity(current uint32) fwota.DeviceIdentity {
	var identity fwota.DeviceIdentity
	fwota.EncodeID(identity.ProductID[:], "moonlamp")
	fwota.EncodeID(identity.BoardID[:], "generic-esp32-devkit-30pin")
	fwota.EncodeID(identity.FlashLayoutID[:], "lunar-esp32-ab-v1")
	identity.HardwareRevision = 0 // Unknown development PCB revision.
	identity.MCUFamily = fwota.MCUFamilyESP32
	identity.MCUVariant = detectedMCUVariant()
	identity.MCURevision = detectedMCURevision()
	identity.FlashCapacityBytes = 4 * 1024 * 1024
	identity.BootloaderABI = 1
	identity.ReleaseChannel = fwota.ChannelDevelopment
	identity.CurrentFirmwareVersion = current
	return identity
}
