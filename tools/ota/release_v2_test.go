package main

import (
	"crypto/sha256"
	"encoding/binary"
	"testing"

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
	if string(out[24+fwota.ImageDescriptorSize:]) != string(image[24:]) {
		t.Fatal("original segment and trailing data changed")
	}
	const newHashOffset = 64 + fwota.ImageDescriptorSize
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
