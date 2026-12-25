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

	fwota "esp32-wifi/ota/v2"
)

func releaseV2(args []string) error {
	fs := flag.NewFlagSet("release-v2", flag.ContinueOnError)
	bin := fs.String("bin", "", "TinyGo .bin output")
	elfPath := fs.String("elf", "", "TinyGo .elf output from the same build")
	version := fs.Uint("version", 0, "monotonically increasing firmware version")
	outDir := fs.String("o", "dist-v2", "output directory")
	product := fs.String("product", "moonlamp", "product identifier")
	board := fs.String("board", "", "exact board profile identifier (required)")
	layout := fs.String("flash-layout", "", "exact flash layout identifier (required)")
	hwMin := fs.Uint("hardware-rev-min", 0, "minimum supported hardware revision")
	hwMax := fs.Uint("hardware-rev-max", 0, "maximum supported hardware revision")
	flashBytes := fs.Uint("minimum-flash-bytes", 0, "minimum flash capacity in bytes (required)")
	bootABI := fs.Uint("bootloader-abi", 0, "required bootloader ABI (required)")
	channelName := fs.String("channel", "development", "release channel: development or stable")
	unsigned := fs.Bool("unsigned", false, "USB-only development package; emits images but no OTA metadata")
	mcuFamily := fs.String("mcu-family", "esp32", "MCU family identifier")
	mcuVariant := fs.String("mcu-variant", "esp32-d0wd-v3", "exact MCU variant identifier")
	mcuRevisionMin := fs.Uint("mcu-revision-min", 301, "minimum MCU silicon revision (major*100+minor)")
	mcuRevisionMax := fs.Uint("mcu-revision-max", 301, "maximum MCU silicon revision (major*100+minor)")
	if err := fs.Parse(args); err != nil {
		return err
	}
	if *bin == "" || *elfPath == "" || *version == 0 || *board == "" ||
		*layout == "" || *flashBytes == 0 || *bootABI == 0 ||
		*version > 0xFFFFFFFF || *hwMin > 0xFFFF || *hwMax > 0xFFFF || *flashBytes > 0xFFFFFFFF || *bootABI > 0xFFFF || *mcuRevisionMin > 0xFFFF || *mcuRevisionMax > 0xFFFF {
		return errors.New("release-v2 requires -bin, -elf, -version, -board, -flash-layout, -minimum-flash-bytes and -bootloader-abi; numeric identity fields must fit their encoded widths")
	}
	if *hwMax < *hwMin {
		return errors.New("hardware revision maximum is below minimum")
	}
	if *mcuRevisionMax < *mcuRevisionMin {
		return errors.New("MCU silicon revision maximum is below minimum")
	}
	var channel fwota.Channel
	switch *channelName {
	case "development":
		channel = fwota.ChannelDevelopment
	case "stable":
		channel = fwota.ChannelStable
		if *hwMin == 0 {
			return errors.New("stable releases cannot target unknown hardware revision zero")
		}
	default:
		return errors.New("channel must be development or stable")
	}
	if *mcuFamily != "esp32" || *mcuVariant != "esp32-d0wd-v3" {
		return errors.New("this release tool currently supports only esp32 / esp32-d0wd-v3")
	}

	image, err := os.ReadFile(*bin)
	if err != nil {
		return err
	}
	dromSym, err := symbol(*elfPath, "_drom_flash_addr")
	if err != nil {
		return err
	}
	relocated := [2][]byte{}
	for slot, target := range []uint32{slotA, slotB} {
		relocated[slot], err = relocate(image, dromSym, target)
		if err != nil {
			return err
		}
		if len(relocated[slot])+fwota.ImageDescriptorSize > slotSize {
			return fmt.Errorf("slot %c image plus descriptor exceeds slot capacity", 'A'+slot)
		}
	}
	finalSize := uint32(len(relocated[0]) + fwota.ImageDescriptorSize)
	if uint32(len(relocated[1])+fwota.ImageDescriptorSize) != finalSize {
		return errors.New("relocated slot images have different lengths")
	}

	var descriptor fwota.Descriptor
	descriptor.FirmwareVersion = uint32(*version)
	descriptor.HardwareRevisionMin = uint16(*hwMin)
	descriptor.HardwareRevisionMax = uint16(*hwMax)
	descriptor.RequiredBootloaderABI = uint16(*bootABI)
	descriptor.ReleaseChannel = channel
	descriptor.MCUFamily = fwota.MCUFamilyESP32
	descriptor.MCUVariant = fwota.MCUVariantESP32D0WDV3
	descriptor.MCURevisionMin = uint16(*mcuRevisionMin)
	descriptor.MCURevisionMax = uint16(*mcuRevisionMax)
	if !fwota.EncodeID(descriptor.ProductID[:], *product) ||
		!fwota.EncodeID(descriptor.BoardID[:], *board) ||
		!fwota.EncodeID(descriptor.FlashLayoutID[:], *layout) {
		return errors.New("product, board, or flash-layout ID is invalid or too long")
	}
	descriptor.MinimumFlashBytes = uint32(*flashBytes)
	descriptor.ImageSize = [2]uint32{finalSize, finalSize}

	for slot := range []uint32{slotA, slotB} {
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
		fmt.Printf("OTA v2 development images packaged for USB only: board %s, image size %d bytes; no OTA metadata emitted\n", *board, finalSize)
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
		descriptor.FirmwareVersion, *board, *channelName, finalSize, len(metadata))
	return nil
}

// insertImageDescriptor places the 128-byte descriptor after the ESP image
// header, before all segments, then recalculates the appended image SHA-256.
// The ESP segment XOR checksum is unchanged because the descriptor is not a
// loadable segment and the segment payloads remain byte-for-byte identical.
func insertImageDescriptor(image []byte, descriptor [fwota.ImageDescriptorSize]byte) ([]byte, error) {
	if len(image) < 24 || image[0] != 0xE9 {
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
