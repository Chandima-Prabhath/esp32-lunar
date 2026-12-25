// Package v2 defines the fixed-width OTA v2 metadata contract.
// It is deliberately independent of hardware and safe to use from host Go
// tests and the constrained TinyGo firmware.
package v2

import (
	"bytes"
	"encoding/binary"
	"errors"
)

const (
	DescriptorSize = 192
	MetadataSize   = 268
	EnvelopeVersion = 2
	MaxImageSize   = 0x1E0000
)

var (
	ErrMalformed = errors.New("malformed OTA v2 metadata")
	ErrInvalid   = errors.New("invalid OTA v2 descriptor")
)

var metadataMagic = [8]byte{'L', 'U', 'N', 'A', 'R', 'O', 'T', 'A'}

// SignatureDomain is prepended to descriptor bytes before Ed25519 signing.
const SignatureDomain = "MOONLAMP-OTA-MANIFEST-V2\x00"

type Channel uint8

const (
	ChannelStable      Channel = 1
	ChannelDevelopment Channel = 2
)

const (
	MCUFamilyESP32 uint8 = 1
	MCUVariantESP32D0WDV3 uint16 = 1
)

// Descriptor is the complete authenticated release and compatibility identity.
type Descriptor struct {
	FirmwareVersion uint32
	HardwareRevisionMin uint16
	HardwareRevisionMax uint16
	RequiredBootloaderABI uint16
	ReleaseChannel Channel
	MCUFamily uint8
	MCUVariant uint16
	ProductID string
	BoardID string
	FlashLayoutID string
	MinimumFlashBytes uint32
	ImageSize [2]uint32
	ImageSHA256 [2][32]byte
}

func validID(s string, width int) bool {
	if len(s) == 0 || len(s) > width {
		return false
	}
	for i := 0; i < len(s); i++ {
		c := s[i]
		if !((c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '-') {
			return false
		}
	}
	return true
}

func validate(d Descriptor) error {
	if d.FirmwareVersion == 0 ||
		d.HardwareRevisionMax < d.HardwareRevisionMin ||
		d.RequiredBootloaderABI == 0 ||
		(d.ReleaseChannel != ChannelStable && d.ReleaseChannel != ChannelDevelopment) ||
		d.MCUFamily != MCUFamilyESP32 ||
		d.MCUVariant != MCUVariantESP32D0WDV3 ||
		!validID(d.ProductID, 24) ||
		!validID(d.BoardID, 32) ||
		!validID(d.FlashLayoutID, 24) ||
		d.MinimumFlashBytes == 0 {
		return ErrInvalid
	}
	for i := 0; i < 2; i++ {
		if d.ImageSize[i] == 0 || d.ImageSize[i] > MaxImageSize {
			return ErrInvalid
		}
	}
	return nil
}

func putID(dst []byte, value string) {
	clear(dst)
	copy(dst, value)
}

func readID(src []byte) (string, bool) {
	end := bytes.IndexByte(src, 0)
	if end < 0 {
		end = len(src)
	} else {
		for _, b := range src[end:] {
			if b != 0 {
				return "", false
			}
		}
	}
	value := string(src[:end])
	return value, validID(value, len(src))
}

// MarshalDescriptor encodes a descriptor into its canonical 192-byte form.
func MarshalDescriptor(d Descriptor) ([DescriptorSize]byte, error) {
	var out [DescriptorSize]byte
	if err := validate(d); err != nil {
		return out, err
	}
	binary.LittleEndian.PutUint16(out[0:2], 2)
	binary.LittleEndian.PutUint16(out[2:4], DescriptorSize)
	binary.LittleEndian.PutUint32(out[4:8], d.FirmwareVersion)
	binary.LittleEndian.PutUint16(out[8:10], d.HardwareRevisionMin)
	binary.LittleEndian.PutUint16(out[10:12], d.HardwareRevisionMax)
	binary.LittleEndian.PutUint16(out[12:14], d.RequiredBootloaderABI)
	out[14] = byte(d.ReleaseChannel)
	out[15] = d.MCUFamily
	binary.LittleEndian.PutUint16(out[16:18], d.MCUVariant)
	putID(out[18:42], d.ProductID)
	putID(out[42:74], d.BoardID)
	putID(out[74:98], d.FlashLayoutID)
	binary.LittleEndian.PutUint32(out[98:102], d.MinimumFlashBytes)
	binary.LittleEndian.PutUint32(out[102:106], d.ImageSize[0])
	copy(out[106:138], d.ImageSHA256[0][:])
	binary.LittleEndian.PutUint32(out[138:142], d.ImageSize[1])
	copy(out[142:174], d.ImageSHA256[1][:])
	// 174..191 is reserved and remains zero.
	return out, nil
}

// ParseDescriptor validates and decodes exactly one canonical descriptor.
func ParseDescriptor(raw []byte) (Descriptor, error) {
	var d Descriptor
	if len(raw) != DescriptorSize ||
		binary.LittleEndian.Uint16(raw[0:2]) != 2 ||
		binary.LittleEndian.Uint16(raw[2:4]) != DescriptorSize {
		return d, ErrMalformed
	}
	for _, b := range raw[174:DescriptorSize] {
		if b != 0 {
			return d, ErrMalformed
		}
	}
	var ok bool
	if d.ProductID, ok = readID(raw[18:42]); !ok {
		return Descriptor{}, ErrMalformed
	}
	if d.BoardID, ok = readID(raw[42:74]); !ok {
		return Descriptor{}, ErrMalformed
	}
	if d.FlashLayoutID, ok = readID(raw[74:98]); !ok {
		return Descriptor{}, ErrMalformed
	}
	d.FirmwareVersion = binary.LittleEndian.Uint32(raw[4:8])
	d.HardwareRevisionMin = binary.LittleEndian.Uint16(raw[8:10])
	d.HardwareRevisionMax = binary.LittleEndian.Uint16(raw[10:12])
	d.RequiredBootloaderABI = binary.LittleEndian.Uint16(raw[12:14])
	d.ReleaseChannel = Channel(raw[14])
	d.MCUFamily = raw[15]
	d.MCUVariant = binary.LittleEndian.Uint16(raw[16:18])
	d.MinimumFlashBytes = binary.LittleEndian.Uint32(raw[98:102])
	d.ImageSize[0] = binary.LittleEndian.Uint32(raw[102:106])
	copy(d.ImageSHA256[0][:], raw[106:138])
	d.ImageSize[1] = binary.LittleEndian.Uint32(raw[138:142])
	copy(d.ImageSHA256[1][:], raw[142:174])
	if err := validate(d); err != nil {
		return Descriptor{}, err
	}
	return d, nil
}

// MarshalMetadata builds the exact envelope consumed by firmware.
func MarshalMetadata(descriptor Descriptor, signature [64]byte) ([MetadataSize]byte, error) {
	var out [MetadataSize]byte
	raw, err := MarshalDescriptor(descriptor)
	if err != nil {
		return out, err
	}
	copy(out[0:8], metadataMagic[:])
	binary.LittleEndian.PutUint16(out[8:10], EnvelopeVersion)
	binary.LittleEndian.PutUint16(out[10:12], DescriptorSize)
	copy(out[12:12+DescriptorSize], raw[:])
	copy(out[12+DescriptorSize:], signature[:])
	return out, nil
}

// ParseMetadata accepts only the exact OTA v2 envelope size and framing.
func ParseMetadata(raw []byte) (Descriptor, [64]byte, error) {
	var signature [64]byte
	if len(raw) != MetadataSize ||
		!bytes.Equal(raw[0:8], metadataMagic[:]) ||
		binary.LittleEndian.Uint16(raw[8:10]) != EnvelopeVersion ||
		binary.LittleEndian.Uint16(raw[10:12]) != DescriptorSize {
		return Descriptor{}, signature, ErrMalformed
	}
	d, err := ParseDescriptor(raw[12 : 12+DescriptorSize])
	if err != nil {
		return Descriptor{}, signature, err
	}
	copy(signature[:], raw[12+DescriptorSize:])
	return d, signature, nil
}
