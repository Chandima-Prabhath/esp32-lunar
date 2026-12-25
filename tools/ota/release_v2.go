package main

import (
	"crypto/ed25519"
	"crypto/sha256"
	"encoding/base64"
	"encoding/binary"
	"encoding/hex"
	"errors"
	"flag"
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"esp32-wifi/internal/boardprofile"
	fwota "esp32-wifi/ota/v2"
)

func validateReleasePlatform(profile boardprofile.Profile) error {
	switch profile.Platform {
	case "esp32", "esp32s3":
		return nil
	default:
		return fmt.Errorf("OTA image packaging for MCU platform %q is not implemented yet", profile.Platform)
	}
}

func validateReleaseSigningPlatform(profile boardprofile.Profile, unsigned bool) error {
	if profile.Platform == "esp32s3" && !unsigned {
		return errors.New("signed ESP32-S3 OTA is disabled until its bootloader and rollback path are implemented")
	}
	return nil
}

func releaseV2(args []string) error {
	fs := flag.NewFlagSet("release-v2", flag.ContinueOnError)
	bin := fs.String("bin", "", "TinyGo .bin output")
	elfPath := fs.String("elf", "", "TinyGo .elf output from the same build")
	version := fs.Uint("version", 0, "monotonically increasing firmware version")
	outDir := fs.String("o", "dist-v2", "output directory")
	profilePath := fs.String("profile", "", "canonical board firmware-profile.json (required)")
	expectedChannel := fs.String("expected-channel", "", "optional channel assertion: development or stable")
	unsigned := fs.Bool("unsigned", false, "USB-only development package; emits images but no OTA metadata")
	if err := fs.Parse(args); err != nil {
		return err
	}
	if *bin == "" || *elfPath == "" || *version == 0 || *version > 0xFFFFFFFF || *profilePath == "" {
		return errors.New("release-v2 requires -bin, -elf, -version and -profile")
	}
	profile, err := boardprofile.Load(*profilePath)
	if err != nil {
		return err
	}
	if err := validateReleasePlatform(profile); err != nil {
		return err
	}
	if err := validateReleaseSigningPlatform(profile, *unsigned); err != nil {
		return err
	}
	channel := fwota.ChannelDevelopment
	if profile.ReleaseChannel == "stable" {
		channel = fwota.ChannelStable
	}
	if *expectedChannel != "" && *expectedChannel != profile.ReleaseChannel {
		return fmt.Errorf("selected profile channel is %s, expected %s", profile.ReleaseChannel, *expectedChannel)
	}

	image, err := os.ReadFile(*bin)
	if err != nil {
		return err
	}
	relocated := [2][]byte{}
	slots := []uint32{profile.SlotAOffset, profile.SlotBOffset}
	switch profile.Platform {
	case "esp32":
		dromSym, err := symbol(*elfPath, "_drom_flash_addr")
		if err != nil {
			return err
		}
		for slot, target := range slots {
			relocated[slot], err = relocate(image, dromSym, target, profile.SlotSizeBytes)
			if err != nil {
				return err
			}
		}
	case "esp32s3":
		layout, err := loadESP32S3ELFLayout(*elfPath, profile)
		if err != nil {
			return err
		}
		if err := validateESP32S3ELFImage(*elfPath, image, layout); err != nil {
			return err
		}
		for slot, target := range slots {
			relocated[slot], err = relocateESP32S3(image, layout, profile, target, profile.SlotSizeBytes)
			if err != nil {
				return err
			}
		}
	}
	for slot := range relocated {
		if uint64(len(relocated[slot])+fwota.ImageDescriptorSize) > uint64(profile.SlotSizeBytes) {
			return fmt.Errorf("slot %c image plus descriptor exceeds slot capacity", 'A'+slot)
		}
	}
	finalSize := uint32(len(relocated[0]) + fwota.ImageDescriptorSize)
	if uint32(len(relocated[1])+fwota.ImageDescriptorSize) != finalSize {
		return errors.New("relocated slot images have different lengths")
	}

	var descriptor fwota.Descriptor
	descriptor.FirmwareVersion = uint32(*version)
	descriptor.HardwareRevisionMin = profile.HardwareRevisionMin
	descriptor.HardwareRevisionMax = profile.HardwareRevisionMax
	descriptor.RequiredBootloaderABI = profile.BootloaderABI
	descriptor.ReleaseChannel = channel
	descriptor.MCUFamily = profile.MCUFamilyID
	descriptor.MCUVariant = profile.MCUVariantID
	descriptor.MCURevisionMin = profile.MCURevisionMin
	descriptor.MCURevisionMax = profile.MCURevisionMax
	if !fwota.EncodeID(descriptor.ProductID[:], profile.ProductID) ||
		!fwota.EncodeID(descriptor.BoardID[:], profile.BoardID) ||
		!fwota.EncodeID(descriptor.FlashLayoutID[:], profile.FlashLayoutID) {
		return errors.New("board profile contains an invalid product, board, or flash-layout ID")
	}
	descriptor.MinimumFlashBytes = profile.FlashCapacityBytes
	descriptor.ImageSize = [2]uint32{finalSize, finalSize}

	for slot := range []uint32{profile.SlotAOffset, profile.SlotBOffset} {
		imageDescriptor := fwota.ImageDescriptor{
			FirmwareVersion: descriptor.FirmwareVersion,
			HardwareRevisionMin: descriptor.HardwareRevisionMin,
			HardwareRevisionMax: descriptor.HardwareRevisionMax,
			RequiredBootloaderABI: descriptor.RequiredBootloaderABI,
			MCUFamily: descriptor.MCUFamily,
			MCUVariant: descriptor.MCUVariant,
			MCURevisionMin: descriptor.MCURevisionMin,
			MCURevisionMax: descriptor.MCURevisionMax,
			ReleaseChannel: descriptor.ReleaseChannel,
			ProductID: descriptor.ProductID,
			BoardID: descriptor.BoardID,
			FlashLayoutID: descriptor.FlashLayoutID,
			MinimumFlashBytes: descriptor.MinimumFlashBytes,
			ImageSize: finalSize,
		}
		encoded, err := fwota.MarshalImageDescriptor(imageDescriptor)
		if err != nil {
			return err
		}
		finalImage, err := insertImageDescriptor(relocated[slot], encoded)
		if err != nil {
			return err
		}
		if uint32(len(finalImage)) != finalSize {
			return errors.New("image descriptor insertion produced an unexpected image size")
		}
		descriptor.ImageSHA256[slot] = sha256.Sum256(finalImage)
		relocated[slot] = finalImage
	}
	if _, err := fwota.MarshalDescriptor(descriptor); err != nil {
		return err
	}
	if *unsigned && channel != fwota.ChannelDevelopment {
		return errors.New("unsigned packages are restricted to development channel and USB installation")
	}
	if *unsigned {
		if err := os.MkdirAll(*outDir, 0o755); err != nil {
			return err
		}
		if err := os.Remove(filepath.Join(*outDir, "metadata.bin")); err != nil && !errors.Is(err, os.ErrNotExist) {
			return err
		}
		for slot, name := range []string{"a", "b"} {
			if err := os.WriteFile(filepath.Join(*outDir, "app-"+name+".bin"), relocated[slot], 0o644); err != nil {
				return err
			}
		}
		if profile.Platform == "esp32s3" {
			fmt.Printf("ESP32-S3 development images packaged for validation only: board %s, image size %d bytes; signed OTA remains disabled until S3 bootloader support exists\n", profile.BoardID, finalSize)
		} else {
			fmt.Printf("OTA v2 development images packaged for USB only: board %s, image size %d bytes; no OTA metadata emitted\n", profile.BoardID, finalSize)
		}
		return nil
	}

	keyText := strings.TrimSpace(os.Getenv("OTA_PRIVATE_KEY"))
	if keyText == "" {
		return errors.New("OTA_PRIVATE_KEY is required for OTA v2; unsigned OTA v2 releases are not emitted")
	}
	seed, err := base64.StdEncoding.DecodeString(keyText)
	if err != nil || len(seed) != ed25519.SeedSize {
		return errors.New("OTA_PRIVATE_KEY is not a valid base64 Ed25519 seed")
	}
	privateKey := ed25519.NewKeyFromSeed(seed)
	publicSource, err := os.ReadFile("ota/pubkey.go")
	if err != nil {
		return err
	}
	var expected strings.Builder
	for _, value := range privateKey.Public().(ed25519.PublicKey) {
		expected.WriteString("0x" + hex.EncodeToString([]byte{value}) + ", ")
	}
	if !strings.Contains(string(publicSource), "{"+strings.TrimSuffix(expected.String(), ", ")+"}") {
		return errors.New("OTA_PRIVATE_KEY does not match ota/pubkey.go")
	}

	payload, err := fwota.SigningPayload(descriptor)
	if err != nil {
		return err
	}
	signatureBytes := ed25519.Sign(privateKey, payload[:])
	var signature [64]byte
	copy(signature[:], signatureBytes)
	metadata, err := fwota.MarshalMetadata(descriptor, signature)
	if err != nil {
		return err
	}
	if err := os.MkdirAll(*outDir, 0o755); err != nil {
		return err
	}
	for slot, name := range []string{"a", "b"} {
		if err := os.WriteFile(filepath.Join(*outDir, "app-"+name+".bin"), relocated[slot], 0o644); err != nil {
			return err
		}
	}
	if err := os.WriteFile(filepath.Join(*outDir, "metadata.bin"), metadata[:], 0o644); err != nil {
		return err
	}
	fmt.Printf("OTA v2 release %d: board %s, channel %s, image size %d bytes; signed metadata %d bytes\n",
		descriptor.FirmwareVersion, profile.BoardID, profile.ReleaseChannel, finalSize, len(metadata))
	return nil
}

// insertImageDescriptor places the 128-byte descriptor after the ESP image
// header, before all segments, then recalculates the appended image SHA-256.
// The ESP segment XOR checksum is unchanged because the descriptor is not a
// loadable segment and the segment payloads remain byte-for-byte identical.
func insertImageDescriptor(image []byte, descriptor [fwota.ImageDescriptorSize]byte) ([]byte, error) {
	if len(image) < fwota.ImageDescriptorOffset || image[0] != 0xE9 {
		return nil, errors.New("cannot insert descriptor into a non-ESP32 image")
	}
	off := 24
	for i := 0; i < int(image[1]); i++ {
		if off+8 > len(image) {
			return nil, errors.New("truncated ESP32 segment header")
		}
		length := int(binary.LittleEndian.Uint32(image[off+4 : off+8]))
		off += 8
		if length < 0 || off+length > len(image) {
			return nil, errors.New("truncated ESP32 segment payload")
		}
		off += length
	}
	hashOffset := (off + 16) &^ 15
	if hashOffset+32 > len(image) {
		return nil, errors.New("ESP32 image is missing its appended SHA-256")
	}
	out := make([]byte, len(image)+fwota.ImageDescriptorSize)
	copy(out[:24], image[:24])
	copy(out[24:24+fwota.ImageDescriptorSize], descriptor[:])
	copy(out[24+fwota.ImageDescriptorSize:], image[24:])
	newHashOffset := hashOffset + fwota.ImageDescriptorSize
	digest := sha256.Sum256(out[:newHashOffset])
	copy(out[newHashOffset:newHashOffset+sha256.Size], digest[:])
	return out, nil
}
