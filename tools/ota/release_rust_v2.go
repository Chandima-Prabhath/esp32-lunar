package main

import (
    "crypto/ed25519"
    "crypto/sha256"
    "bytes"
    "encoding/json"
    "io"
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

type rustOTAProfile struct {
    SchemaVersion uint32 `json:"schema_version"`
    Platform string `json:"platform"`
    Status string `json:"status"`
    ProductID string `json:"product_id"`
    BoardID string `json:"board_id"`
    HardwareRevisionMin uint16 `json:"hardware_revision_min"`
    HardwareRevisionMax uint16 `json:"hardware_revision_max"`
    MCUFamilyID uint8 `json:"mcu_family_id"`
    MCUVariantID uint16 `json:"mcu_variant_id"`
    MCURevisionMin uint16 `json:"mcu_revision_min"`
    MCURevisionMax uint16 `json:"mcu_revision_max"`
    FlashCapacityBytes uint32 `json:"flash_capacity_bytes"`
    SlotAOffset uint32 `json:"slot_a_offset"`
    SlotBOffset uint32 `json:"slot_b_offset"`
    SlotSizeBytes uint32 `json:"slot_size_bytes"`
    FlashLayoutID string `json:"flash_layout_id"`
    BootloaderABI uint16 `json:"bootloader_abi"`
    ReleaseChannel string `json:"release_channel"`
    ChipID uint16 `json:"chip_id"`
}

func (p rustOTAProfile) validate() error {
    validID := func(value string, max int) bool {
        if value == "" || len(value) > max { return false }
        for i := 0; i < len(value); i++ {
            c := value[i]
            if !((c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '-') { return false }
        }
        return true
    }
    if p.SchemaVersion != 1 || p.Platform != "esp32" || (p.Status != "hardware-confirmed" && p.Status != "verified") ||
        p.ProductID != "moonlamp" || p.BoardID != "esp32-prototype" ||
        !validID(p.ProductID,24) || !validID(p.BoardID,32) || !validID(p.FlashLayoutID,24) ||
        p.MCUFamilyID != fwota.MCUFamilyESP32 || p.MCUVariantID != fwota.MCUVariantESP32D0WDV3 ||
        p.ChipID != 0 || p.MCURevisionMin == 0 || p.MCURevisionMax < p.MCURevisionMin ||
        p.HardwareRevisionMax < p.HardwareRevisionMin || p.FlashCapacityBytes == 0 ||
        p.SlotSizeBytes == 0 || p.BootloaderABI == 0 ||
        p.SlotAOffset%4096 != 0 || p.SlotBOffset%4096 != 0 || p.SlotSizeBytes%4096 != 0 ||
        uint64(p.SlotAOffset)+uint64(p.SlotSizeBytes) > uint64(p.SlotBOffset) ||
        uint64(p.SlotBOffset)+uint64(p.SlotSizeBytes) > uint64(p.FlashCapacityBytes) {
        return errors.New("invalid or unsupported Rust OTA board profile")
    }
    if p.ReleaseChannel != "development" && p.ReleaseChannel != "stable" {
        return errors.New("Rust OTA release channel must be development or stable")
    }
    if p.ReleaseChannel == "stable" && (p.Status != "verified" || p.HardwareRevisionMin == 0) {
        return errors.New("stable OTA requires a verified profile with a known PCB revision")
    }
    return nil
}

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

    profileData, err := os.ReadFile(*profilePath)
    if err != nil { return err }
    decoder := json.NewDecoder(bytes.NewReader(profileData))
    decoder.DisallowUnknownFields()
    var board rustOTAProfile
    if err := decoder.Decode(&board); err != nil { return err }
    var trailing any
    if err := decoder.Decode(&trailing); err != io.EOF { return errors.New("Rust OTA profile contains trailing data") }
    if err := board.validate(); err != nil { return err }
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

