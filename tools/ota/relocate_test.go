package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/binary"
	"testing"

	fwota "esp32-wifi/ota/v2"
)

const (
	testIRAMAddress = uint32(0x40080000)
	testDRAMAddress = uint32(0x3FFB0000)
	testDROMAddress = uint32(0x00010000)
	testDROMOffset  = 0xF000
	testIROMOffset  = 0x1F000
)

func tinyGoImageWithFlashPayloads() []byte {
	image := make([]byte, 0x20000)
	image[0] = 0xE9
	image[1] = 2
	binary.LittleEndian.PutUint32(image[4:8], testIRAMAddress)

	off := 24
	binary.LittleEndian.PutUint32(image[off:off+4], testIRAMAddress)
	binary.LittleEndian.PutUint32(image[off+4:off+8], 4)
	copy(image[off+8:off+12], []byte{0x11, 0x22, 0x33, 0x44})
	off += 12

	binary.LittleEndian.PutUint32(image[off:off+4], testDRAMAddress)
	binary.LittleEndian.PutUint32(image[off+4:off+8], 4)
	binary.LittleEndian.PutUint32(image[off+8:off+12], testDROMAddress)
	off += 12

	checksumOffset := (off + 16) &^ 15
	checksum := byte(0xEF)
	for _, value := range image[32:36] {
		checksum ^= value
	}
	for _, value := range image[44:48] {
		checksum ^= value
	}
	image[checksumOffset-1] = checksum
	digest := sha256.Sum256(image[:checksumOffset])
	copy(image[checksumOffset:checksumOffset+sha256.Size], digest[:])

	copy(image[testDROMOffset:], []byte("DROM-PAYLOAD"))
	copy(image[testIROMOffset:], []byte("IROM-PAYLOAD"))
	return image
}

func imageSegmentWord(image []byte, address uint32) (uint32, bool) {
	off := fwota.ImagePrefixSize
	for i := 0; i < int(image[1]); i++ {
		if off+8 > len(image) {
			return 0, false
		}
		segmentAddress := binary.LittleEndian.Uint32(image[off : off+4])
		length := int(binary.LittleEndian.Uint32(image[off+4 : off+8]))
		off += 8
		if length < 0 || off+length > len(image) {
			return 0, false
		}
		if segmentAddress == address && length >= 4 {
			return binary.LittleEndian.Uint32(image[off : off+4]), true
		}
		off += length
	}
	return 0, false
}

func verifyImageChecksumAndHash(t *testing.T, image []byte) {
	t.Helper()
	off := fwota.ImagePrefixSize
	sum := byte(0xEF)
	for i := 0; i < int(image[1]); i++ {
		if off+8 > len(image) {
			t.Fatal("truncated segment header")
		}
		length := int(binary.LittleEndian.Uint32(image[off+4 : off+8]))
		off += 8
		if length < 0 || off+length > len(image) {
			t.Fatal("truncated segment data")
		}
		for _, value := range image[off : off+length] {
			sum ^= value
		}
		off += length
	}
	hashOffset := (off + 16) &^ 15
	if hashOffset+sha256.Size > len(image) {
		t.Fatal("missing appended image hash")
	}
	if image[hashOffset-1] != sum {
		t.Fatalf("ESP image checksum = %#x, want %#x", image[hashOffset-1], sum)
	}
	digest := sha256.Sum256(image[:hashOffset])
	if !bytes.Equal(image[hashOffset:hashOffset+sha256.Size], digest[:]) {
		t.Fatal("ESP image SHA-256 does not cover the relocated RAM image")
	}
}

func TestRelocateKeepsDROMAndIROMAlignedAfterDescriptorInsertion(t *testing.T) {
	for _, slot := range []struct {
		name string
		offset uint32
		wantDROM uint32
		wantIROM uint32
	}{
		{name: "slot A", offset: 0x11000, wantDROM: 0x30000, wantIROM: 0x40000},
		{name: "slot B", offset: 0x201000, wantDROM: 0x220000, wantIROM: 0x230000},
	} {
		t.Run(slot.name, func(t *testing.T) {
			relocated, err := relocate(tinyGoImageWithFlashPayloads(), testDRAMAddress, slot.offset, 0x1E0000)
			if err != nil {
				t.Fatal(err)
			}
			var descriptor [fwota.ImageDescriptorSize]byte
			packaged, err := insertImageDescriptor(relocated, descriptor)
			if err != nil {
				t.Fatal(err)
			}

			drom, ok := imageSegmentWord(packaged, testDRAMAddress)
			if !ok {
				t.Fatal("_drom_flash_addr was not preserved in the DRAM segment")
			}
			if drom != slot.wantDROM || drom%0x10000 != 0 {
				t.Fatalf("DROM flash address = %#x, want aligned %#x", drom, slot.wantDROM)
			}
			if got := slot.offset + testDROMOffset + 0xFF80 + fwota.ImageDescriptorSize; got != drom {
				t.Fatalf("DROM payload location = %#x, pointer says %#x", got, drom)
			}
			if got := slot.offset + testIROMOffset + 0xFF80 + fwota.ImageDescriptorSize; got != slot.wantIROM {
				t.Fatalf("IROM payload location = %#x, want %#x", got, slot.wantIROM)
			}
			dromOffset := int(drom - slot.offset)
			iromOffset := int(slot.wantIROM - slot.offset)
			if !bytes.Equal(packaged[dromOffset:dromOffset+12], []byte("DROM-PAYLOAD")) {
				t.Fatal("DROM payload did not remain at the MMU-mapped flash address")
			}
			if !bytes.Equal(packaged[iromOffset:iromOffset+12], []byte("IROM-PAYLOAD")) {
				t.Fatal("IROM payload did not remain at the MMU-mapped flash address")
			}
			if uint32(len(packaged)) > 0x1E0000 {
				t.Fatalf("packaged image exceeds slot: %d bytes", len(packaged))
			}
			verifyImageChecksumAndHash(t, packaged)
		})
	}
}
