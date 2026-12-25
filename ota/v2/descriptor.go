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
	MaxImageSize   = 0x3E0000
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
	MCUFamilyESP32S3 uint8 = 2

	MCUVariantESP32D0WDV3 uint16 = 1
	MCUVariantESP32S3 uint16 = 1
	MCUVariantESP32S3R8 uint16 = 2
)

// validMCUIdentity rejects unknown family/variant combinations. Variant IDs
// are scoped to their family, so the same numeric variant ID may be reused.
func validMCUIdentity(family uint8, variant uint16) bool {
	switch family {
	case MCUFamilyESP32:
		return variant == MCUVariantESP32D0WDV3
	case MCUFamilyESP32S3:
		return variant == MCUVariantESP32S3 || variant == MCUVariantESP32S3R8
	default:
		return false
	}
}

// Descriptor is the complete authenticated release and compatibility identity.
type Descriptor struct {
	FirmwareVersion uint32
	HardwareRevisionMin uint16
	HardwareRevisionMax uint16
	RequiredBootloaderABI uint16
	ReleaseChannel Channel
	MCUFamily uint8
	MCUVariant uint16
	MCURevisionMin uint16
	MCURevisionMax uint16
	ProductID [24]byte
	BoardID [32]byte
	FlashLayoutID [24]byte
	MinimumFlashBytes uint32
	ImageSize [2]uint32
	ImageSHA256 [2][32]byte
}

func validID(src []byte) bool {
	end := len(src)
	for i, c := range src {
		if c == 0 {
			end = i
			for _, tail := range src[i:] {
				if tail != 0 {
					return false
				}
			}
			break
		}
		if !((c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '-') {
			return false
		}
	}
	return end > 0
}

// EncodeID writes a lowercase ASCII identifier into a zero-padded fixed field.
// It returns false for an empty, oversized, or invalid identifier.
func EncodeID(dst []byte, value string) bool {
	if len(value) == 0 || len(value) > len(dst) {
		return false
	}
	for i := 0; i < len(value); i++ {
		c := value[i]
		if !((c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '-') {
			return false
		}
	}
	clear(dst)
	copy(dst, value)
	return true
}

func validate(d Descriptor) error {
	if d.FirmwareVersion == 0 ||
		d.HardwareRevisionMax < d.HardwareRevisionMin ||
		d.RequiredBootloaderABI == 0 ||
		(d.ReleaseChannel != ChannelStable && d.ReleaseChannel != ChannelDevelopment) ||
		!validMCUIdentity(d.MCUFamily, d.MCUVariant) ||
		d.MCURevisionMax < d.MCURevisionMin ||
		!validID(d.ProductID[:]) ||
		!validID(d.BoardID[:]) ||
		!validID(d.FlashLayoutID[:]) ||
		d.MinimumFlashBytes == 0 {
		return ErrInvalid
	}
	for i := 0; i < 2; i++ {
		if d.ImageSize[i] < ImagePrefixSize || d.ImageSize[i] > MaxImageSize {
			return ErrInvalid
		}
	}
	return nil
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
	binary.LittleEndian.PutUint16(out[18:20], d.MCURevisionMin)
	binary.LittleEndian.PutUint16(out[20:22], d.MCURevisionMax)
	copy(out[22:46], d.ProductID[:])
	copy(out[46:78], d.BoardID[:])
	copy(out[78:102], d.FlashLayoutID[:])
	binary.LittleEndian.PutUint32(out[102:106], d.MinimumFlashBytes)
	binary.LittleEndian.PutUint32(out[106:110], d.ImageSize[0])
	copy(out[110:142], d.ImageSHA256[0][:])
	binary.LittleEndian.PutUint32(out[142:146], d.ImageSize[1])
	copy(out[146:178], d.ImageSHA256[1][:])
	// 178..191 is reserved and remains zero.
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
	for _, b := range raw[178:DescriptorSize] {
		if b != 0 {
			return d, ErrMalformed
		}
	}
	copy(d.ProductID[:], raw[22:46])
	copy(d.BoardID[:], raw[46:78])
	copy(d.FlashLayoutID[:], raw[78:102])
	if !validID(d.ProductID[:]) || !validID(d.BoardID[:]) || !validID(d.FlashLayoutID[:]) {
		return Descriptor{}, ErrMalformed
	}
	d.FirmwareVersion = binary.LittleEndian.Uint32(raw[4:8])
	d.HardwareRevisionMin = binary.LittleEndian.Uint16(raw[8:10])
	d.HardwareRevisionMax = binary.LittleEndian.Uint16(raw[10:12])
	d.RequiredBootloaderABI = binary.LittleEndian.Uint16(raw[12:14])
	d.ReleaseChannel = Channel(raw[14])
	d.MCUFamily = raw[15]
	d.MCUVariant = binary.LittleEndian.Uint16(raw[16:18])
	d.MCURevisionMin = binary.LittleEndian.Uint16(raw[18:20])
	d.MCURevisionMax = binary.LittleEndian.Uint16(raw[20:22])
	d.MinimumFlashBytes = binary.LittleEndian.Uint32(raw[102:106])
	d.ImageSize[0] = binary.LittleEndian.Uint32(raw[106:110])
	copy(d.ImageSHA256[0][:], raw[110:142])
	d.ImageSize[1] = binary.LittleEndian.Uint32(raw[142:146])
	copy(d.ImageSHA256[1][:], raw[146:178])
	if err := validate(d); err != nil {
		return Descriptor{}, err
	}
	return d, nil
}

// SignaturePayloadSize is the exact number of bytes authenticated by Ed25519.
const SignaturePayloadSize = len(SignatureDomain) + DescriptorSize

// SigningPayload returns the domain-separated canonical descriptor bytes.
// Both the release signer and device verifier must use this exact payload.
func SigningPayload(d Descriptor) ([SignaturePayloadSize]byte, error) {
	var payload [SignaturePayloadSize]byte
	descriptor, err := MarshalDescriptor(d)
	if err != nil {
		return payload, err
	}
	copy(payload[:], SignatureDomain)
	copy(payload[len(SignatureDomain):], descriptor[:])
	return payload, nil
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
