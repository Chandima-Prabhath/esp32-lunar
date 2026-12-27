package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/binary"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func validRustOTAProfile() rustOTAProfile {
	return rustOTAProfile{
		SchemaVersion: 1, Platform: "esp32", Status: "hardware-confirmed",
		ProductID: "moonlamp", BoardID: "esp32-prototype",
		MCUFamilyID: 1, MCUVariantID: 1, MCURevisionMin: 301, MCURevisionMax: 301,
		FlashCapacityBytes: 4 * 1024 * 1024, SlotAOffset: 0x140000, SlotBOffset: 0x260000,
		SlotSizeBytes: 0x120000, FlashLayoutID: "lunar-esp32-idf-ab-v1",
		BootloaderABI: 2, ReleaseChannel: "development", ChipID: 0,
	}
}

func writeRustOTAProfile(t *testing.T, profile rustOTAProfile) string {
	t.Helper()
	data, err := json.Marshal(profile)
	if err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(t.TempDir(), "profile.json")
	if err := os.WriteFile(path, data, 0o600); err != nil {
		t.Fatal(err)
	}
	return path
}

// makeStandardESPImage creates a structurally valid, checksum-protected ESP-IDF
// image of the requested aligned length. Its segment payload is deliberately
// large enough to exercise realistic OTA slot sizing rather than tiny fixtures.
func makeStandardESPImage(t *testing.T, length int) []byte {
	t.Helper()
	if length < 128 || length%16 != 0 {
		t.Fatalf("image length must be a realistic 16-byte-aligned size: %d", length)
	}

	const headerSize = 24
	const segmentHeaderSize = 8
	const appendedHashSize = sha256.Size
	hashOffset := length - appendedHashSize
	segmentEnd := hashOffset - 16
	segmentLength := segmentEnd - headerSize - segmentHeaderSize
	if segmentLength <= 0 {
		t.Fatalf("image length is too small for a segment: %d", length)
	}

	image := make([]byte, length)
	image[0] = 0xE9
	image[1] = 1
	binary.LittleEndian.PutUint32(image[4:8], 0x40000000)
	binary.LittleEndian.PutUint16(image[12:14], 0)
	binary.LittleEndian.PutUint16(image[15:17], 301)
	binary.LittleEndian.PutUint16(image[17:19], 301)
	image[23] = 1
	binary.LittleEndian.PutUint32(image[24:28], 0x3FFB0000)
	binary.LittleEndian.PutUint32(image[28:32], uint32(segmentLength))

	checksum := byte(0xEF)
	for i := headerSize + segmentHeaderSize; i < segmentEnd; i++ {
		image[i] = byte((i*31 + 7) % 251)
		checksum ^= image[i]
	}
	image[hashOffset-1] = checksum
	digest := sha256.Sum256(image[:hashOffset])
	copy(image[hashOffset:], digest[:])
	return image
}

func TestRustOTAProfileRejectsUnknownPCBRevisionForStable(t *testing.T) {
	profile := validRustOTAProfile()
	if err := profile.validate(); err != nil {
		t.Fatal(err)
	}
	profile.ReleaseChannel = "stable"
	if err := profile.validate(); err == nil {
		t.Fatal("stable profile accepted with unknown PCB revision")
	}
}

func TestRustOTAProfileFileIsConsistent(t *testing.T) {
	data, err := os.ReadFile("../../experiments/rust-esp32/boards/profiles/esp32-prototype.json")
	if err != nil {
		t.Fatal(err)
	}
	decoder := json.NewDecoder(bytes.NewReader(data))
	decoder.DisallowUnknownFields()
	var profile rustOTAProfile
	if err := decoder.Decode(&profile); err != nil {
		t.Fatal(err)
	}
	if err := profile.validate(); err != nil {
		t.Fatal(err)
	}
}

func TestRustOTAReleaseAcceptsRealisticESPImageSize(t *testing.T) {
	image := makeStandardESPImage(t, 0x110000)
	if err := validateRustESPImage(image, 0, 301, 301); err != nil {
		t.Fatalf("realistic standard ESP-IDF image was rejected: %v", err)
	}

	dir := t.TempDir()
	imagePath := filepath.Join(dir, "app.bin")
	if err := os.WriteFile(imagePath, image, 0o600); err != nil {
		t.Fatal(err)
	}
	profilePath := writeRustOTAProfile(t, validRustOTAProfile())
	t.Setenv("OTA_PRIVATE_KEY", "")

	err := releaseRustV2([]string{
		"-bin", imagePath,
		"-profile", profilePath,
		"-version", "1",
		"-o", filepath.Join(dir, "release"),
	})
	if err == nil || !strings.Contains(err.Error(), "OTA_PRIVATE_KEY must contain") {
		t.Fatalf("expected image validation to pass and signing-key check to be reached, got: %v", err)
	}
}

func TestRustOTAReleaseRejectsImageLargerThanSlot(t *testing.T) {
	image := makeStandardESPImage(t, 0x120010)
	dir := t.TempDir()
	imagePath := filepath.Join(dir, "oversized-app.bin")
	if err := os.WriteFile(imagePath, image, 0o600); err != nil {
		t.Fatal(err)
	}
	profilePath := writeRustOTAProfile(t, validRustOTAProfile())
	t.Setenv("OTA_PRIVATE_KEY", "")

	err := releaseRustV2([]string{
		"-bin", imagePath,
		"-profile", profilePath,
		"-version", "1",
		"-o", filepath.Join(dir, "release"),
	})
	if err == nil || !strings.Contains(err.Error(), "OTA slot holds") {
		t.Fatalf("expected OTA slot-size rejection before signing, got: %v", err)
	}
}
