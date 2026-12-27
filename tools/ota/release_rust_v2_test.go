package main

import (
    "crypto/ed25519"
    "crypto/rand"
    "crypto/sha256"
    "encoding/binary"
    "testing"

    fwota "esp32-wifi/ota/v2"
)

func makeRustESPImageForTest() []byte {
    image := make([]byte, 24+8+5)
    image[0], image[1] = 0xE9, 1
    binary.LittleEndian.PutUint32(image[4:8], 0x40000000)
    binary.LittleEndian.PutUint16(image[12:14], 0)
    binary.LittleEndian.PutUint16(image[15:17], 300)
    binary.LittleEndian.PutUint16(image[17:19], 0xFFFF)
    image[23] = 1
    binary.LittleEndian.PutUint32(image[24:28], 0x3FFB0000)
    binary.LittleEndian.PutUint32(image[28:32], 5)
    copy(image[32:37], []byte{1,2,3,4,5})
    checksum := byte(0xEF)
    for _, value := range image[32:37] { checksum ^= value }
    checksumOffset := ((len(image)+16)&^15)-1
    padded := make([]byte, checksumOffset+1)
    copy(padded, image)
    padded[checksumOffset] = checksum
    digest := sha256.Sum256(padded)
    return append(padded, digest[:]...)
}

func TestValidateRustESPImage(t *testing.T) {
    image := makeRustESPImageForTest()
    if err := validateRustESPImage(image, 0, 301, 301); err != nil { t.Fatal(err) }
    if err := validateRustESPImage(image, 9, 301, 301); err == nil { t.Fatal("wrong chip accepted") }
    image[33] ^= 1
    if err := validateRustESPImage(image, 0, 301, 301); err == nil { t.Fatal("corrupt image accepted") }
}

func TestRustV2MetadataUsesSharedOTAProtocol(t *testing.T) {
    image := makeRustESPImageForTest()
    public, private, err := ed25519.GenerateKey(rand.Reader)
    if err != nil { t.Fatal(err) }
    digest := sha256.Sum256(image)
    descriptor := fwota.Descriptor{
        FirmwareVersion: 42, HardwareRevisionMin: 0, HardwareRevisionMax: 0,
        RequiredBootloaderABI: 2, ReleaseChannel: fwota.ChannelDevelopment,
        MCUFamily: fwota.MCUFamilyESP32, MCUVariant: fwota.MCUVariantESP32D0WDV3,
        MCURevisionMin: 301, MCURevisionMax: 301, MinimumFlashBytes: 4*1024*1024,
        ImageSize: [2]uint32{uint32(len(image)), uint32(len(image))},
        ImageSHA256: [2][32]byte{digest, digest},
    }
    if !fwota.EncodeID(descriptor.ProductID[:], "moonlamp") ||
        !fwota.EncodeID(descriptor.BoardID[:], "esp32-prototype") ||
        !fwota.EncodeID(descriptor.FlashLayoutID[:], "lunar-esp32-idf-ab-v1") { t.Fatal("invalid IDs") }
    payload, err := fwota.SigningPayload(descriptor)
    if err != nil { t.Fatal(err) }
    sigBytes := ed25519.Sign(private, payload[:])
    var signature [64]byte
    copy(signature[:], sigBytes)
    envelope, err := fwota.MarshalMetadata(descriptor, signature)
    if err != nil { t.Fatal(err) }
    parsed, parsedSignature, err := fwota.ParseMetadata(envelope[:])
    if err != nil { t.Fatal(err) }
    parsedPayload, err := fwota.SigningPayload(parsed)
    if err != nil { t.Fatal(err) }
    if parsed != descriptor || !ed25519.Verify(public, parsedPayload[:], parsedSignature[:]) {
        t.Fatal("Rust OTA v2 metadata failed round-trip/signature verification")
    }
}
