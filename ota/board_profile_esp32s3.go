//go:build esp32s3

// Candidate compile-only profile. No flash layout is approved for S3 yet.
// OTA remains disabled until physical flash discovery and a product layout
// have been validated. Keep these layout values zero so accidental use fails
// closed rather than targeting guessed flash addresses.
package ota

const (
	boardProfileProductID = "moonlamp"
	boardProfilePlatform = "esp32s3"
	boardProfileBoardID = "esp32-s3-devkitc-1-n16r8"
	boardProfileHardwareRevision = 0
	boardProfileHardwareRevisionMin = 0
	boardProfileHardwareRevisionMax = 0
	boardProfileMCUFamily = 2
	boardProfileMCUVariant = 1
	boardProfileMCURevisionMin = 0
	boardProfileMCURevisionMax = 0
	boardProfileFlashCapacityBytes = 0
	boardProfileSectorSize = 0
	boardProfileBootloaderOffset = 0
	boardProfileStateAddr = 0
	boardProfileConfigAddr = 0
	boardProfileSlotA = 0
	boardProfileSlotB = 0
	boardProfileSlotSize = 0
	boardProfileFlashLayoutID = "unprovisioned-esp32s3"
	boardProfileBootloaderABI = 0
	boardProfileReleaseChannel = 0
	boardProfileStateMagic = 0x3254534C
	boardProfileStateFormatVersion = 2
	boardProfileStateConfirmed = 0
	boardProfileStatePending = 1
	boardProfileStateTrying = 2
	boardProfileStateRecordSize = 32
	boardProfileImageDescriptorOffset = 24
	boardProfileImageDescriptorSize = 128
	boardProfileImagePrefixSize = 152
	boardProfileImageDescriptorCRCOffset = 118
	boardProfileImageDescriptorReservedOffset = 122
	boardProfileImageDescriptorReservedSize = 6
)

const (
	boardProfileFlashDataOffsetBytes = 0
	boardProfileFlashDataSizeBytes = 0
)
