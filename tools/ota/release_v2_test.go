package main

import (
	"crypto/sha256"
	"encoding/binary"
	"testing"

	"esp32-wifi/internal/boardprofile"
	fwota "esp32-wifi/ota/v2"
)

func TestInsertImageDescriptorPreservesSegmentsAndRehashes(t *testing.T) {
	image := make([]byte, 96)
	image[0] = 0xE9
	image[1] = 1
	binary.LittleEndian.PutUint32(image[24:28], 0x3FFB0000)
	binary.LittleEndian.PutUint32(image[28:32], 16)
	for i := 0; i < 16; i++ {
		image[32+i] = byte(i + 1)
	}
	var descriptor [fwota.ImageDescriptorSize]byte
	copy(descriptor[:], []byte("LUNARIMG"))
	out, err := insertImageDescriptor(image, descriptor)
	if err != nil {
		t.Fatal(err)
	}
	if len(out) != len(image)+fwota.ImageDescriptorSize {
		t.Fatalf("output length %d", len(out))
	}
	if string(out[:24]) != string(image[:24]) {
		t.Fatal("ESP image header changed")
	}
	if string(out[24:24+fwota.ImageDescriptorSize]) != string(descriptor[:]) {
		t.Fatal("descriptor not inserted immediately after ESP image header")
	}
	const oldHashOffset = 64
	const newHashOffset = oldHashOffset + fwota.ImageDescriptorSize
	if string(out[24+fwota.ImageDescriptorSize:newHashOffset]) != string(image[24:oldHashOffset]) {
		t.Fatal("original segment data or checksum padding changed")
	}
	want := sha256.Sum256(out[:newHashOffset])
	if string(out[newHashOffset:newHashOffset+sha256.Size]) != string(want[:]) {
		t.Fatal("appended image SHA-256 was not recalculated")
	}
}

func TestInsertImageDescriptorRejectsTruncatedImage(t *testing.T) {
	for _, image := range [][]byte{
		nil,
		make([]byte, 24),
		append([]byte{0xE9, 1}, make([]byte, 22)...),
	} {
		var descriptor [fwota.ImageDescriptorSize]byte
		if _, err := insertImageDescriptor(image, descriptor); err == nil {
			t.Fatalf("accepted malformed image with %d bytes", len(image))
		}
	}
}

func TestReleaseV2PlatformAndSigningGates(t *testing.T) {
	classic := boardprofile.Profile{Platform: "esp32"}
	if err := validateReleasePlatform(classic); err != nil {
		t.Fatalf("classic ESP32 profile rejected: %v", err)
	}
	if err := validateReleaseSigningPlatform(classic, false); err != nil {
		t.Fatalf("classic ESP32 signed release rejected: %v", err)
	}

	s3 := boardprofile.Profile{Platform: "esp32s3"}
	if err := validateReleasePlatform(s3); err != nil {
		t.Fatalf("ESP32-S3 image packager rejected: %v", err)
	}
	if err := validateReleaseSigningPlatform(s3, true); err != nil {
		t.Fatalf("ESP32-S3 unsigned validation package rejected: %v", err)
	}
	if err := validateReleaseSigningPlatform(s3, false); err == nil {
		t.Fatal("signed ESP32-S3 OTA accepted before its bootloader and rollback path exist")
	}
	if err := validateReleasePlatform(boardprofile.Profile{Platform: "esp32c3"}); err == nil {
		t.Fatal("unsupported MCU platform accepted")
	}
}
