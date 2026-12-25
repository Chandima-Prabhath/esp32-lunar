//go:build esp32s3

package ota

import (
	"runtime/volatile"
	"unsafe"

	fwota "esp32-wifi/ota/v2"
)

const (
	s3EFuseBlock1Word3 uintptr = 0x60007050
	s3EFuseBlock1Word4 uintptr = 0x60007054
	s3EFuseBlock1Word5 uintptr = 0x60007058
	s3EFuseBlock2Word4 uintptr = 0x6000706c

	// ESP-IDF v5.5's ESP32-S3 ROM linker map exports
	// rom_spiflash_legacy_data at this address. It is a pointer to
	// esp_rom_spiflash_legacy_data_t; its chip_size field is word 1.
	s3ROMFlashLegacyDataPointer uintptr = 0x3fceffe4
)

func readS3EFuseWord(address uintptr) uint32 {
	return volatile.LoadUint32((*uint32)(unsafe.Pointer(address)))
}

// readS3FlashCapacityBytes reads the ROM's detected SPI flash chip size.
// It does not infer capacity from the module ordering code or board profile.
func readS3FlashCapacityBytes() uint32 {
	romData := volatile.LoadUint32((*uint32)(unsafe.Pointer(s3ROMFlashLegacyDataPointer)))
	if romData == 0 || romData&3 != 0 {
		return 0
	}
	const chipSizeOffset = uintptr(4) // esp_rom_spiflash_chip_t.device_id precedes chip_size
	return volatile.LoadUint32((*uint32)(unsafe.Pointer(uintptr(romData) + chipSizeOffset)))
}

func detectedMCUVariant() uint16 {
	return detectESP32S3MCUVariant(
		readS3EFuseWord(s3EFuseBlock1Word3),
		readS3EFuseWord(s3EFuseBlock1Word4),
		readS3EFuseWord(s3EFuseBlock1Word5),
	)
}

func detectedMCURevision() uint16 {
	return detectESP32S3MCURevision(
		readS3EFuseWord(s3EFuseBlock1Word3),
		readS3EFuseWord(s3EFuseBlock1Word5),
		readS3EFuseWord(s3EFuseBlock2Word4),
	)
}

// deviceIdentity combines the candidate board profile with runtime silicon
// and flash discovery. The profile deliberately has no approved slot layout,
// ABI, or release channel yet, so this identity cannot authorize OTA updates.
func deviceIdentity(current uint32) fwota.DeviceIdentity {
	var identity fwota.DeviceIdentity
	if boardProfilePlatform != "esp32s3" || boardProfileMCUFamily != fwota.MCUFamilyESP32S3 {
		return identity
	}

	variant := detectedMCUVariant()
	if variant == s3MCUVariantUnknown || variant != uint16(boardProfileMCUVariant) {
		return identity
	}
	revision := detectedMCURevision()
	if revision < boardProfileMCURevisionMin || revision > boardProfileMCURevisionMax {
		return identity
	}
	flashCapacity := readS3FlashCapacityBytes()
	if flashCapacity == 0 ||
		(boardProfileFlashCapacityBytes != 0 && flashCapacity != boardProfileFlashCapacityBytes) {
		return identity
	}
	if !fwota.EncodeID(identity.ProductID[:], boardProfileProductID) ||
		!fwota.EncodeID(identity.BoardID[:], boardProfileBoardID) ||
		!fwota.EncodeID(identity.FlashLayoutID[:], boardProfileFlashLayoutID) {
		return fwota.DeviceIdentity{}
	}

	identity.HardwareRevision = boardProfileHardwareRevision
	identity.HardwareRevisionMin = boardProfileHardwareRevisionMin
	identity.HardwareRevisionMax = boardProfileHardwareRevisionMax
	identity.MCUFamily = fwota.MCUFamilyESP32S3
	identity.MCUVariant = variant
	identity.MCURevision = revision
	identity.MCURevisionMin = boardProfileMCURevisionMin
	identity.MCURevisionMax = boardProfileMCURevisionMax
	identity.FlashCapacityBytes = flashCapacity
	identity.SlotSizeBytes = boardProfileSlotSize
	identity.BootloaderABI = boardProfileBootloaderABI
	identity.ReleaseChannel = fwota.Channel(boardProfileReleaseChannel)
	identity.CurrentFirmwareVersion = current
	return identity
}

 // CurrentDeviceIdentity returns the runtime-detected identity for this MCU
 // combined with its generated board profile. Unknown or mismatched hardware
 // returns a zero identity so release compatibility fails closed.
func CurrentDeviceIdentity(current uint32) fwota.DeviceIdentity {
	return deviceIdentity(current)
}
