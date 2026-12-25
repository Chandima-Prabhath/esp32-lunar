package v2

import (
	"bytes"
	"encoding/binary"
	"errors"
)

const (
	ImageDescriptorOffset               = 24
	ImageDescriptorSize                 = 128
	ImagePrefixSize                     = ImageDescriptorOffset + ImageDescriptorSize
	ImageDescriptorCRCOffset            = 118
	ImageDescriptorReservedOffset       = 122
	ImageDescriptorReservedSize         = 6
)

var imageMagic = [8]byte{'L', 'U', 'N', 'A', 'R', 'I', 'M', 'G'}

var ErrImageDescriptor = errors.New("invalid OTA v2 image descriptor")

// ImageDescriptor is embedded at image offset 24, before the first segment.
type ImageDescriptor struct {
	FirmwareVersion uint32
	HardwareRevisionMin uint16
	HardwareRevisionMax uint16
	RequiredBootloaderABI uint16
	MCUFamily uint8
	MCUVariant uint16
	MCURevisionMin uint16
	MCURevisionMax uint16
	ReleaseChannel Channel
	ProductID [24]byte
	BoardID [32]byte
	FlashLayoutID [24]byte
	MinimumFlashBytes uint32
	ImageSize uint32
}

func crc32IEEE(data []byte) uint32 {
	crc := uint32(0xFFFFFFFF)
	for _, value := range data {
		crc ^= uint32(value)
		for bit := 0; bit < 8; bit++ {
			mask := uint32(0) - (crc & 1)
			crc = (crc >> 1) ^ (0xEDB88320 & mask)
		}
	}
	return ^crc
}

func validateImageDescriptor(d ImageDescriptor) error {
	if d.FirmwareVersion == 0 ||
		d.HardwareRevisionMax < d.HardwareRevisionMin ||
		d.RequiredBootloaderABI == 0 ||
		d.MCUFamily != MCUFamilyESP32 ||
		d.MCUVariant != MCUVariantESP32D0WDV3 ||
		d.MCURevisionMax < d.MCURevisionMin ||
		(d.ReleaseChannel != ChannelStable && d.ReleaseChannel != ChannelDevelopment) ||
		!validID(d.ProductID[:]) ||
		!validID(d.BoardID[:]) ||
		!validID(d.FlashLayoutID[:]) ||
		d.MinimumFlashBytes == 0 ||
		d.ImageSize < ImagePrefixSize || d.ImageSize > MaxImageSize {
		return ErrImageDescriptor
	}
	return nil
}

// MarshalImageDescriptor returns the canonical 128-byte image descriptor.
func MarshalImageDescriptor(d ImageDescriptor) ([ImageDescriptorSize]byte, error) {
	var out [ImageDescriptorSize]byte
	if err := validateImageDescriptor(d); err != nil {
		return out, err
	}
	copy(out[0:8], imageMagic[:])
	binary.LittleEndian.PutUint16(out[8:10], 1)
	binary.LittleEndian.PutUint16(out[10:12], ImageDescriptorSize)
	binary.LittleEndian.PutUint32(out[12:16], d.FirmwareVersion)
	binary.LittleEndian.PutUint16(out[16:18], d.HardwareRevisionMin)
	binary.LittleEndian.PutUint16(out[18:20], d.HardwareRevisionMax)
	binary.LittleEndian.PutUint16(out[20:22], d.RequiredBootloaderABI)
	out[22] = d.MCUFamily
	binary.LittleEndian.PutUint16(out[23:25], d.MCUVariant)
	binary.LittleEndian.PutUint16(out[25:27], d.MCURevisionMin)
	binary.LittleEndian.PutUint16(out[27:29], d.MCURevisionMax)
	out[29] = byte(d.ReleaseChannel)
	copy(out[30:54], d.ProductID[:])
	copy(out[54:86], d.BoardID[:])
	copy(out[86:110], d.FlashLayoutID[:])
	binary.LittleEndian.PutUint32(out[110:114], d.MinimumFlashBytes)
	binary.LittleEndian.PutUint32(out[114:118], d.ImageSize)
	binary.LittleEndian.PutUint32(out[ImageDescriptorCRCOffset:ImageDescriptorCRCOffset+4], crc32IEEE(out[:ImageDescriptorCRCOffset]))
	return out, nil
}

// ParseImageDescriptor validates one exact embedded image descriptor.
func ParseImageDescriptor(raw []byte) (ImageDescriptor, error) {
	var d ImageDescriptor
	if len(raw) != ImageDescriptorSize ||
		!bytes.Equal(raw[0:8], imageMagic[:]) ||
		binary.LittleEndian.Uint16(raw[8:10]) != 1 ||
		binary.LittleEndian.Uint16(raw[10:12]) != ImageDescriptorSize ||
		binary.LittleEndian.Uint32(raw[ImageDescriptorCRCOffset:ImageDescriptorCRCOffset+4]) != crc32IEEE(raw[:ImageDescriptorCRCOffset]) {
		return d, ErrImageDescriptor
	}
	for _, value := range raw[ImageDescriptorReservedOffset:ImageDescriptorReservedOffset+ImageDescriptorReservedSize] {
		if value != 0 {
			return ImageDescriptor{}, ErrImageDescriptor
		}
	}
	d.FirmwareVersion = binary.LittleEndian.Uint32(raw[12:16])
	d.HardwareRevisionMin = binary.LittleEndian.Uint16(raw[16:18])
	d.HardwareRevisionMax = binary.LittleEndian.Uint16(raw[18:20])
	d.RequiredBootloaderABI = binary.LittleEndian.Uint16(raw[20:22])
	d.MCUFamily = raw[22]
	d.MCUVariant = binary.LittleEndian.Uint16(raw[23:25])
	d.MCURevisionMin = binary.LittleEndian.Uint16(raw[25:27])
	d.MCURevisionMax = binary.LittleEndian.Uint16(raw[27:29])
	d.ReleaseChannel = Channel(raw[29])
	copy(d.ProductID[:], raw[30:54])
	copy(d.BoardID[:], raw[54:86])
	copy(d.FlashLayoutID[:], raw[86:110])
	d.MinimumFlashBytes = binary.LittleEndian.Uint32(raw[110:114])
	d.ImageSize = binary.LittleEndian.Uint32(raw[114:118])
	if err := validateImageDescriptor(d); err != nil {
		return ImageDescriptor{}, err
	}
	return d, nil
}

// MatchImageDescriptor ensures a slot image belongs to the authenticated
// release descriptor. slot is 0 for A or 1 for B.
func MatchImageDescriptor(release Descriptor, image ImageDescriptor, slot uint32) error {
	if slot > 1 || validate(release) != nil || validateImageDescriptor(image) != nil ||
		release.FirmwareVersion != image.FirmwareVersion ||
		release.HardwareRevisionMin != image.HardwareRevisionMin ||
		release.HardwareRevisionMax != image.HardwareRevisionMax ||
		release.RequiredBootloaderABI != image.RequiredBootloaderABI ||
		release.MCUFamily != image.MCUFamily ||
		release.MCUVariant != image.MCUVariant ||
		release.MCURevisionMin != image.MCURevisionMin ||
		release.MCURevisionMax != image.MCURevisionMax ||
		release.ReleaseChannel != image.ReleaseChannel ||
		!bytes.Equal(release.ProductID[:], image.ProductID[:]) ||
		!bytes.Equal(release.BoardID[:], image.BoardID[:]) ||
		!bytes.Equal(release.FlashLayoutID[:], image.FlashLayoutID[:]) ||
		release.MinimumFlashBytes != image.MinimumFlashBytes ||
		release.ImageSize[slot] != image.ImageSize {
		return ErrImageDescriptor
	}
	return nil
}
