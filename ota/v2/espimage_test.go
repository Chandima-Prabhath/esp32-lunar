package v2

import (
	"bytes"
	"crypto/sha256"
	"encoding/binary"
	"errors"
	"testing"
)

func validESP32Image(t *testing.T) []byte {
	t.Helper()
	release := testDescriptor(t)
	imageSize := uint32(224)
	imageDescriptor := imageDescriptorFromRelease(t, release, 0)
	imageDescriptor.ImageSize = imageSize
	encoded, err := MarshalImageDescriptor(imageDescriptor)
	if err != nil {
		t.Fatal(err)
	}
	image := make([]byte, imageSize)
	image[0] = 0xE9
	image[1] = 1
	binary.LittleEndian.PutUint32(image[4:8], 0x40080000)
	copy(image[24:152], encoded[:])
	binary.LittleEndian.PutUint32(image[152:156], 0x40080000)
	binary.LittleEndian.PutUint32(image[156:160], 16)
	for i := 160; i < 176; i++ {
		image[i] = byte(i)
	}
	checksum := byte(0xEF)
	for _, value := range image[160:176] {
		checksum ^= value
	}
	image[191] = checksum
	digest := sha256.Sum256(image[:192])
	copy(image[192:], digest[:])
	return image
}

func TestValidateESP32ImagePrefix(t *testing.T) {
	image := validESP32Image(t)
	descriptor, err := ValidateESP32ImagePrefix(image[:ImagePrefixSize], uint32(len(image)))
	if err != nil {
		t.Fatal(err)
	}
	if descriptor.FirmwareVersion != 42 || descriptor.ImageSize != uint32(len(image)) {
		t.Fatalf("unexpected prefix descriptor: %+v", descriptor)
	}
	tests := []struct {
		name string
		prefix []byte
		size uint32
	}{
		{"truncated prefix", image[:ImagePrefixSize-1], uint32(len(image))},
		{"wrong image magic", append([]byte(nil), image[:ImagePrefixSize]...), uint32(len(image))},
		{"wrong image size", image[:ImagePrefixSize], uint32(len(image)-1)},
	}
	tests[1].prefix[0] = 0
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			if _, err := ValidateESP32ImagePrefix(tt.prefix, tt.size); !errors.Is(err, ErrESP32Image) {
				t.Fatalf("got %v, want ErrESP32Image", err)
			}
		})
	}
}

func TestValidateESP32ImageAcceptsValidImage(t *testing.T) {
	image := validESP32Image(t)
	descriptor, err := ValidateESP32Image(bytes.NewReader(image), uint32(len(image)))
	if err != nil {
		t.Fatal(err)
	}
	if descriptor.ImageSize != uint32(len(image)) || descriptor.FirmwareVersion != 42 {
		t.Fatalf("unexpected image descriptor: %+v", descriptor)
	}
}

func TestValidateESP32ImageRejectsCorruptionAndBounds(t *testing.T) {
	base := validESP32Image(t)
	tests := []struct {
		name string
		mutate func([]byte)
	}{
		{"magic", func(b []byte) { b[0] = 0 }},
		{"descriptor", func(b []byte) { b[24] ^= 1 }},
		{"segment address", func(b []byte) { binary.LittleEndian.PutUint32(b[152:156], 0x3F400000) }},
		{"segment length", func(b []byte) { binary.LittleEndian.PutUint32(b[156:160], 0xFFFFFFFF) }},
		{"checksum", func(b []byte) { b[191] ^= 1 }},
		{"appended hash", func(b []byte) { b[223] ^= 1 }},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			image := append([]byte(nil), base...)
			tt.mutate(image)
			if _, err := ValidateESP32Image(bytes.NewReader(image), uint32(len(image))); !errors.Is(err, ErrESP32Image) {
				t.Fatalf("got %v, want ErrESP32Image", err)
			}
		})
	}
	if _, err := ValidateESP32Image(bytes.NewReader(base), uint32(len(base)-1)); !errors.Is(err, ErrESP32Image) {
		t.Fatalf("truncated image: got %v", err)
	}
}
