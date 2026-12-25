package v2

import (
	"bytes"
	"crypto/ed25519"
	"encoding/binary"
	"testing"
)

func testDescriptor(t *testing.T) Descriptor {
	t.Helper()
	var d Descriptor
	d.FirmwareVersion = 42
	d.HardwareRevisionMin = 0
	d.HardwareRevisionMax = 0
	d.RequiredBootloaderABI = 2
	d.ReleaseChannel = ChannelDevelopment
	d.MCUFamily = MCUFamilyESP32
	d.MCUVariant = MCUVariantESP32D0WDV3
	d.MCURevisionMin = 301
	d.MCURevisionMax = 301
	if !EncodeID(d.ProductID[:], "moonlamp") ||
		!EncodeID(d.BoardID[:], "generic-esp32-devkit-30pin") ||
		!EncodeID(d.FlashLayoutID[:], "lunar-esp32-ab-v1") {
		t.Fatal("failed to encode test identifiers")
	}
	d.MinimumFlashBytes = 4 * 1024 * 1024
	d.ImageSize = [2]uint32{900000, 900100}
	for i := range d.ImageSHA256[0] {
		d.ImageSHA256[0][i] = byte(i)
		d.ImageSHA256[1][i] = byte(255 - i)
	}
	return d
}

func s3TestDescriptor(t *testing.T) Descriptor {
	t.Helper()
	d := testDescriptor(t)
	d.MCUFamily = MCUFamilyESP32S3
	d.MCUVariant = MCUVariantESP32S3R8
	d.MCURevisionMin = 0
	d.MCURevisionMax = 0
	d.MinimumFlashBytes = 16 * 1024 * 1024
	if !EncodeID(d.BoardID[:], "esp32-s3-devkitc-1-n16r8") || !EncodeID(d.FlashLayoutID[:], "lunar-esp32s3-candidate") {
		t.Fatal("failed to encode S3 test identifiers")
	}
	return d
}

func TestS3DescriptorRoundTripAndMetadataSigning(t *testing.T) {
	want := s3TestDescriptor(t)
	raw, err := MarshalDescriptor(want)
	if err != nil { t.Fatalf("marshal S3 descriptor: %v", err) }
	got, err := ParseDescriptor(raw[:])
	if err != nil { t.Fatalf("parse S3 descriptor: %v", err) }
	if got != want { t.Fatalf("S3 descriptor round trip mismatch: got %+v want %+v", got, want) }
	payload, err := SigningPayload(want)
	if err != nil { t.Fatalf("signing payload: %v", err) }
	if len(payload) != SignaturePayloadSize { t.Fatalf("unexpected signing payload size: %d", len(payload)) }
}

func TestDescriptorRejectsUnsupportedMCUFamilyVariantPairs(t *testing.T) {
	tests := []struct { name string; family uint8; variant uint16 }{
		{"unknown family", 99, 1},
		{"unknown classic ESP32 variant", MCUFamilyESP32, 99},
		{"unknown S3 variant", MCUFamilyESP32S3, 99},
		{"classic family with S3 variant", MCUFamilyESP32, MCUVariantESP32S3R8 + 1},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			d := testDescriptor(t)
			d.MCUFamily, d.MCUVariant = tt.family, tt.variant
			if _, err := MarshalDescriptor(d); err == nil { t.Fatal("unsupported MCU identity accepted") }
		})
	}
}

func TestDescriptorRoundTripAndOffsets(t *testing.T) {
	want := testDescriptor(t)
	raw, err := MarshalDescriptor(want)
	if err != nil {
		t.Fatal(err)
	}
	if len(raw) != DescriptorSize {
		t.Fatalf("descriptor length = %d", len(raw))
	}
	if binary.LittleEndian.Uint16(raw[0:2]) != 2 ||
		binary.LittleEndian.Uint16(raw[2:4]) != DescriptorSize ||
		binary.LittleEndian.Uint32(raw[4:8]) != want.FirmwareVersion ||
		binary.LittleEndian.Uint32(raw[102:106]) != want.MinimumFlashBytes ||
		binary.LittleEndian.Uint32(raw[106:110]) != want.ImageSize[0] ||
		binary.LittleEndian.Uint32(raw[142:146]) != want.ImageSize[1] {
		t.Fatal("descriptor fields are not encoded at their specified offsets")
	}
	if !bytes.Equal(raw[22:30], []byte("moonlamp")) ||
		!bytes.Equal(raw[46:72], []byte("generic-esp32-devkit-30pin")) ||
		!bytes.Equal(raw[78:95], []byte("lunar-esp32-ab-v1")) {
		t.Fatal("identifier fields are not canonically encoded")
	}
	got, err := ParseDescriptor(raw[:])
	if err != nil {
		t.Fatal(err)
	}
	if got != want {
		t.Fatalf("round trip mismatch\n got: %+v\nwant: %+v", got, want)
	}
}

func TestMetadataEnvelopeRoundTrip(t *testing.T) {
	d := testDescriptor(t)
	var sig [64]byte
	for i := range sig {
		sig[i] = byte(i ^ 0xA5)
	}
	raw, err := MarshalMetadata(d, sig)
	if err != nil {
		t.Fatal(err)
	}
	if len(raw) != MetadataSize || string(raw[:8]) != "LUNAROTA" {
		t.Fatalf("unexpected metadata framing: length=%d magic=%q", len(raw), raw[:8])
	}
	if binary.LittleEndian.Uint16(raw[8:10]) != EnvelopeVersion ||
		binary.LittleEndian.Uint16(raw[10:12]) != DescriptorSize {
		t.Fatal("unexpected envelope version or descriptor length")
	}
	got, gotSig, err := ParseMetadata(raw[:])
	if err != nil {
		t.Fatal(err)
	}
	if got != d || gotSig != sig {
		t.Fatal("metadata round trip mismatch")
	}
}

func TestParseDescriptorRejectsMalformedFields(t *testing.T) {
	base, err := MarshalDescriptor(testDescriptor(t))
	if err != nil {
		t.Fatal(err)
	}
	tests := []struct {
		name string
		mutate func([]byte)
	}{
		{"wrong schema", func(b []byte) { b[0] = 3 }},
		{"wrong descriptor length", func(b []byte) { b[2] = 0 }},
		{"unknown channel", func(b []byte) { b[14] = 9 }},
		{"unknown MCU family", func(b []byte) { b[15] = 9 }},
		{"unknown MCU variant", func(b []byte) { b[16] = 9 }},
		{"invalid identifier", func(b []byte) { b[22] = 'M' }},
		{"nonzero identifier padding", func(b []byte) { b[31] = 'x' }},
		{"reserved byte", func(b []byte) { b[178] = 1 }},
		{"zero firmware version", func(b []byte) { clear(b[4:8]) }},
		{"invalid hardware range", func(b []byte) { binary.LittleEndian.PutUint16(b[8:10], 2); binary.LittleEndian.PutUint16(b[10:12], 1) }},
		{"invalid MCU revision range", func(b []byte) { binary.LittleEndian.PutUint16(b[18:20], 302); binary.LittleEndian.PutUint16(b[20:22], 301) }},
		{"zero image size", func(b []byte) { clear(b[106:110]) }},
		{"oversized image", func(b []byte) { binary.LittleEndian.PutUint32(b[142:146], MaxImageSize+1) }},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			raw := base
			tt.mutate(raw[:])
			if _, err := ParseDescriptor(raw[:]); err == nil {
				t.Fatal("malformed descriptor accepted")
			}
		})
	}
}

func TestParseDescriptorRejectsWrongLength(t *testing.T) {
	base, err := MarshalDescriptor(testDescriptor(t))
	if err != nil {
		t.Fatal(err)
	}
	for _, raw := range [][]byte{nil, base[:DescriptorSize-1], append(base[:], 0)} {
		if _, err := ParseDescriptor(raw); err == nil {
			t.Fatalf("accepted descriptor with length %d", len(raw))
		}
	}
}

func TestParseMetadataRejectsMalformedEnvelope(t *testing.T) {
	base, err := MarshalMetadata(testDescriptor(t), [64]byte{})
	if err != nil {
		t.Fatal(err)
	}
	tests := []struct {
		name string
		mutate func([]byte)
	}{
		{"bad magic", func(b []byte) { b[0] ^= 1 }},
		{"bad envelope version", func(b []byte) { b[8] = 3 }},
		{"bad descriptor length", func(b []byte) { b[10] = 0 }},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			raw := base
			tt.mutate(raw[:])
			if _, _, err := ParseMetadata(raw[:]); err == nil {
				t.Fatal("malformed metadata accepted")
			}
		})
	}
	if _, _, err := ParseMetadata(base[:MetadataSize-1]); err == nil {
		t.Fatal("truncated metadata accepted")
	}
	if _, _, err := ParseMetadata(append(base[:], 0)); err == nil {
		t.Fatal("metadata with trailing byte accepted")
	}
}

func TestEncodeIDRejectsInvalidValues(t *testing.T) {
	for _, value := range []string{"", "UPPER", "has space", "underscore_", "too-long-identifier-value"} {
		var dst [8]byte
		if EncodeID(dst[:], value) {
			t.Fatalf("accepted invalid identifier %q", value)
		}
	}
	var dst [8]byte
	if !EncodeID(dst[:], "abc-123") || string(dst[:7]) != "abc-123" || dst[7] != 0 {
		t.Fatal("valid identifier was not zero-padded")
	}
}

func TestSigningPayloadAuthenticatesCanonicalDescriptor(t *testing.T) {
	d := testDescriptor(t)
	payload, err := SigningPayload(d)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.HasPrefix(payload[:], []byte(SignatureDomain)) {
		t.Fatal("signature payload is missing its domain separator")
	}
	seed := make([]byte, ed25519.SeedSize)
	for i := range seed {
		seed[i] = byte(i + 1)
	}
	privateKey := ed25519.NewKeyFromSeed(seed)
	signature := ed25519.Sign(privateKey, payload[:])
	if !ed25519.Verify(privateKey.Public().(ed25519.PublicKey), payload[:], signature) {
		t.Fatal("signature over canonical descriptor did not verify")
	}
	d.BoardID[0] ^= 1
	tampered, err := SigningPayload(d)
	if err != nil {
		t.Fatal(err)
	}
	if ed25519.Verify(privateKey.Public().(ed25519.PublicKey), tampered[:], signature) {
		t.Fatal("signature remained valid after changing board identity")
	}
}
