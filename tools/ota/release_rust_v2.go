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

func releaseRustV2(args []string) error {
    fs := flag.NewFlagSet("release-rust-v2", flag.ContinueOnError)
    imagePath := fs.String("bin", "", "standard ESP-IDF application image")
    profilePath := fs.String("profile", "experiments/rust-esp32/boards/profiles/esp32-prototype.json", "Rust ESP32 board profile")
    version := fs.Uint("version", 0, "monotonically increasing firmware version")
    outDir := fs.String("o", "dist/rust-v2", "output directory")
    if err := fs.Parse(args); err != nil { return err }
    if *imagePath == "" || *version == 0 || *version > 0xFFFFFFFF {
        return errors.New("release-rust-v2 requires -bin and a nonzero -version")
    }

    board, err := boardprofile.Load(*profilePath)
    if err != nil { return err }
    if board.Platform != "esp32" || board.BoardID != "esp32-prototype" {
        return errors.New("signed Rust OTA v2 packaging is restricted to the classic ESP32 prototype")
    }
    image, err := os.ReadFile(*imagePath)
    if err != nil { return err }
    if uint32(len(image)) > board.SlotSizeBytes {
        return fmt.Errorf("standard ESP-IDF image is %d bytes; OTA slot holds %d", len(image), board.SlotSizeBytes)
    }
    if err := validateRustESPImage(image, 0, board.MCURevisionMin, board.MCURevisionMax); err != nil {
        return fmt.Errorf("invalid standard ESP-IDF image: %w", err)
    }

    channel := fwota.ChannelDevelopment
    if board.ReleaseChannel == "stable" { channel = fwota.ChannelStable }
    descriptor := fwota.Descriptor{
        FirmwareVersion: uint32(*version),
        HardwareRevisionMin: board.HardwareRevisionMin,
        HardwareRevisionMax: board.HardwareRevisionMax,
        RequiredBootloaderABI: board.BootloaderABI,
        ReleaseChannel: channel,
        MCUFamily: board.MCUFamilyID,
        MCUVariant: board.MCUVariantID,
        MCURevisionMin: board.MCURevisionMin,
        MCURevisionMax: board.MCURevisionMax,
        MinimumFlashBytes: board.FlashCapacityBytes,
        ImageSize: [2]uint32{uint32(len(image)), uint32(len(image))},
    }
    if !fwota.EncodeID(descriptor.ProductID[:], board.ProductID) ||
        !fwota.EncodeID(descriptor.BoardID[:], board.BoardID) ||
        !fwota.EncodeID(descriptor.FlashLayoutID[:], board.FlashLayoutID) {
        return errors.New("invalid board profile identity fields")
    }
    digest := sha256.Sum256(image)
    descriptor.ImageSHA256 = [2][32]byte{digest, digest}
    if _, err := fwota.MarshalDescriptor(descriptor); err != nil { return err }

    keyText := strings.TrimSpace(os.Getenv("OTA_PRIVATE_KEY"))
    if keyText == "" { return errors.New("OTA_PRIVATE_KEY must contain the base64 Ed25519 seed") }
    seed, err := base64.StdEncoding.DecodeString(keyText)
    if err != nil || len(seed) != ed25519.SeedSize { return errors.New("invalid OTA_PRIVATE_KEY seed") }
    privateKey := ed25519.NewKeyFromSeed(seed)
    publicSource, err := os.ReadFile("ota/pubkey.go")
    if err != nil { return err }
    var expected strings.Builder
    for _, value := range privateKey.Public().(ed25519.PublicKey) {
        expected.WriteString("0x" + hex.EncodeToString([]byte{value}) + ", ")
    }
    if !strings.Contains(string(publicSource), "{"+strings.TrimSuffix(expected.String(), ", ")+"}") {
        return errors.New("OTA_PRIVATE_KEY does not match ota/pubkey.go")
    }

    payload, err := fwota.SigningPayload(descriptor)
    if err != nil { return err }
    signatureBytes := ed25519.Sign(privateKey, payload[:])
    var signature [64]byte
    copy(signature[:], signatureBytes)
    metadata, err := fwota.MarshalMetadata(descriptor, signature)
    if err != nil { return err }

    if err := os.MkdirAll(*outDir, 0o755); err != nil { return err }
    if err := os.WriteFile(filepath.Join(*outDir, "metadata.bin"), metadata[:], 0o644); err != nil { return err }
    // Standard ESP-IDF images are position-independent between OTA slots.
    if err := os.WriteFile(filepath.Join(*outDir, "app-a.bin"), image, 0o644); err != nil { return err }
    if err := os.WriteFile(filepath.Join(*outDir, "app-b.bin"), image, 0o644); err != nil { return err }
    fmt.Printf("Created signed Rust OTA v2 release %d for %s (%d bytes per slot) in %s\n",
        descriptor.FirmwareVersion, board.BoardID, len(image), *outDir)
    return nil
}

func validateRustESPImage(image []byte, expectedChip uint16, minRevision, maxRevision uint16) error {
    if len(image) < 24+8+1+32 || image[0] != 0xE9 { return errors.New("bad ESP image magic or image too short") }
    if image[1] == 0 || image[1] > 16 { return errors.New("invalid ESP image segment count") }
    if binary.LittleEndian.Uint16(image[12:14]) != expectedChip { return errors.New("wrong ESP chip ID") }
    if image[23] != 1 { return errors.New("appended ESP image SHA-256 is required") }
    for _, value := range image[19:23] { if value != 0 { return errors.New("nonzero reserved ESP image header") } }
    if binary.LittleEndian.Uint32(image[4:8]) == 0 { return errors.New("zero ESP image entry point") }

    imageMin := binary.LittleEndian.Uint16(image[15:17])
    imageMax := binary.LittleEndian.Uint16(image[17:19])
    if imageMin == 0 { imageMin = uint16(image[14]) * 100 }
    if imageMax == 0 { imageMax = 0xFFFF }
    if imageMin > imageMax || minRevision < imageMin || maxRevision > imageMax {
        return errors.New("ESP image silicon revision range excludes board profile")
    }

    offset := 24
    checksum := byte(0xEF)
    for i := 0; i < int(image[1]); i++ {
        if offset+8 > len(image) { return errors.New("truncated ESP image segment header") }
        address := binary.LittleEndian.Uint32(image[offset:offset+4])
        length := binary.LittleEndian.Uint32(image[offset+4:offset+8])
        offset += 8
        if address == 0 || uint64(offset)+uint64(length) > uint64(len(image)) {
            return errors.New("invalid ESP image segment address or length")
        }
        end := offset + int(length)
        for _, value := range image[offset:end] { checksum ^= value }
        offset = end
    }
    checksumOffset := ((offset + 16) &^ 15) - 1
    hashOffset := checksumOffset + 1
    if checksumOffset < offset || hashOffset+sha256.Size != len(image) {
        return errors.New("truncated checksum/hash or unexpected trailing ESP image data")
    }
    if image[checksumOffset] != checksum { return errors.New("ESP image XOR checksum mismatch") }
    digest := sha256.Sum256(image[:hashOffset])
    if string(digest[:]) != string(image[hashOffset:]) { return errors.New("ESP image appended SHA-256 mismatch") }
    return nil
}
