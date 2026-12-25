package ota

const (
	s3MCUVariantUnknown uint16 = 0
	s3MCUVariantBase    uint16 = 1
	s3MCUVariantR8      uint16 = 2
)

// detectESP32S3MCUVariant mirrors the eFuse package/PSRAM_CAP decoding used
// by the second-stage bootloader. Module memory is deliberately not part of
// this silicon identity.
func detectESP32S3MCUVariant(block1Word3, block1Word4, block1Word5 uint32) uint16 {
	packageID := (block1Word3 >> 21) & 7
	psramCapacity := (((block1Word5 >> 19) & 1) << 2) | ((block1Word4 >> 3) & 3)

	if packageID != 0 {
		return s3MCUVariantUnknown
	}
	switch psramCapacity {
	case 0:
		return s3MCUVariantBase
	case 1:
		return s3MCUVariantR8
	default:
		return s3MCUVariantUnknown
	}
}

// detectESP32S3MCURevision mirrors Espressif's S3 revision eFuse encoding,
// including the ECO0 workaround for fields repurposed in BLK1 v1.1.
func detectESP32S3MCURevision(block1Word3, block1Word5, block2Word4 uint32) uint16 {
	minorRaw := (((block1Word5 >> 23) & 1) << 3) | ((block1Word3 >> 18) & 7)
	blockMinor := (block1Word3 >> 24) & 7
	blockMajor := block2Word4 & 3

	if minorRaw&7 == 0 && blockMajor == 1 && blockMinor == 1 {
		return 0
	}
	return uint16(((block1Word5>>24)&3)*100 + minorRaw)
}
