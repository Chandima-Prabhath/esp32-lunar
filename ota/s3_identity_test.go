package ota

import "testing"

func TestDetectESP32S3MCUVariant(t *testing.T) {
	tests := []struct {
		name string
		word3, word4, word5 uint32
		want uint16
	}{
		{name: "base S3", want: s3MCUVariantBase},
		{name: "S3R8 package", word4: 1 << 3, want: s3MCUVariantR8},
		{name: "unsupported package", word3: 1 << 21, want: s3MCUVariantUnknown},
		{name: "unsupported PSRAM capacity", word4: 2 << 3, want: s3MCUVariantUnknown},
		{name: "third PSRAM capacity bit", word5: 1 << 19, want: s3MCUVariantUnknown},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			if got := detectESP32S3MCUVariant(test.word3, test.word4, test.word5); got != test.want {
				t.Fatalf("variant = %d, want %d", got, test.want)
			}
		})
	}
}

func TestDetectESP32S3MCURevision(t *testing.T) {
	tests := []struct {
		name string
		word3, word5, block2Word4 uint32
		want uint16
	}{
		{name: "major one minor two", word3: 2 << 18, word5: 1 << 24, want: 102},
		{name: "ECO0 repurposed fields", word3: 1 << 24, word5: 2 << 24, block2Word4: 1, want: 0},
		{name: "minor high bit", word5: (1 << 23) | (1 << 24), want: 108},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			if got := detectESP32S3MCURevision(test.word3, test.word5, test.block2Word4); got != test.want {
				t.Fatalf("revision = %d, want %d", got, test.want)
			}
		})
	}
}
