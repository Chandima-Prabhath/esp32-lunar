//go:build esp32

package ota

import fwota "esp32-wifi/ota/v2"

// deviceIdentity combines the generated development board profile with
// read-only runtime silicon identity. The 4 MiB flash value is the verified
// capacity of this prototype board; production profiles must supply their
// own capacity and runtime detection implementation.
func deviceIdentity(current uint32) fwota.DeviceIdentity {
	var identity fwota.DeviceIdentity
	fwota.EncodeID(identity.ProductID[:], boardProfileProductID)
	fwota.EncodeID(identity.BoardID[:], boardProfileBoardID)
	fwota.EncodeID(identity.FlashLayoutID[:], boardProfileFlashLayoutID)
	identity.HardwareRevision = boardProfileHardwareRevision
	identity.MCUFamily = uint8(boardProfileMCUFamily)
	identity.MCUVariant = detectedMCUVariant()
	identity.MCURevision = detectedMCURevision()
	identity.FlashCapacityBytes = boardProfileFlashCapacityBytes
	identity.BootloaderABI = boardProfileBootloaderABI
	identity.ReleaseChannel = fwota.Channel(boardProfileReleaseChannel)
	identity.CurrentFirmwareVersion = current
	return identity
}
