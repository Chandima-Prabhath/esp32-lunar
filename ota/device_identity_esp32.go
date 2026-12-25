//go:build esp32

package ota

import fwota "esp32-wifi/ota/v2"

// deviceIdentity combines the generated development board profile with
// read-only runtime silicon identity. The 4 MiB flash value is the verified
// capacity of this prototype board; production profiles must supply their
// own capacity and runtime detection implementation.
func deviceIdentity(current uint32) fwota.DeviceIdentity {
	var identity fwota.DeviceIdentity
	// Fail closed if a generated profile is accidentally paired with this
	// classic-ESP32-only runtime backend.
	if boardProfilePlatform != "esp32" || boardProfileMCUFamily != fwota.MCUFamilyESP32 {
		return identity
	}
	fwota.EncodeID(identity.ProductID[:], boardProfileProductID)
	fwota.EncodeID(identity.BoardID[:], boardProfileBoardID)
	fwota.EncodeID(identity.FlashLayoutID[:], boardProfileFlashLayoutID)
	identity.HardwareRevision = boardProfileHardwareRevision
	identity.HardwareRevisionMin = boardProfileHardwareRevisionMin
	identity.HardwareRevisionMax = boardProfileHardwareRevisionMax
	identity.MCUFamily = uint8(boardProfileMCUFamily)
	identity.MCUVariant = detectedMCUVariant()
	if identity.MCUVariant != uint16(boardProfileMCUVariant) {
		identity.MCUVariant = 0
	}
	identity.MCURevisionMin = boardProfileMCURevisionMin
	identity.MCURevisionMax = boardProfileMCURevisionMax
	identity.MCURevision = detectedMCURevision()
	if identity.MCURevision < boardProfileMCURevisionMin || identity.MCURevision > boardProfileMCURevisionMax {
		identity.MCURevision = 0
	}
	identity.FlashCapacityBytes = boardProfileFlashCapacityBytes
	identity.SlotSizeBytes = boardProfileSlotSize
	identity.BootloaderABI = boardProfileBootloaderABI
	identity.ReleaseChannel = fwota.Channel(boardProfileReleaseChannel)
	identity.CurrentFirmwareVersion = current
	return identity
}

 // CurrentDeviceIdentity returns the runtime-detected identity for this MCU
 // combined with its generated board profile.
func CurrentDeviceIdentity(current uint32) fwota.DeviceIdentity {
	return deviceIdentity(current)
}
