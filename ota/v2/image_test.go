package v2

import (
	"encoding/binary"
	"errors"
	"testing"
)

func imageDescriptorFromRelease(t *testing.T, release Descriptor, slot uint32) ImageDescriptor {
	t.Helper()
	return ImageDescriptor{
		FirmwareVersion: release.FirmwareVersion,
		HardwareRevisionMin: release.HardwareRevisionMin,
		HardwareRevisionMax: release.HardwareRevisionMax,
		RequiredBootloaderABI: release.RequiredBootloaderABI,
		MCUFamily: release.MCUFamily,
		MCUVariant: release.MCUVariant,
		MCURevisionMin: release.MCURevisionMin,
		MCURevisionMax: release.MCURevisionMax,
		ReleaseChannel: release.ReleaseChannel,
		ProductID: release.ProductID,
		BoardID: release.BoardID,
		FlashLayoutID: release.FlashLayoutID,
		MinimumFlashBytes: release.MinimumFlashBytes,
		ImageSize: release.ImageSize[slot],
	}
}

func TestCRC32IEEEKnownVector(t *testing.T) {
	if got := crc32IEEE([]byte("123456789")); got != 0xCBF43926 {
		t.Fatalf("CRC32 = %#08x, want 0xcbf43926", got)
	}
}

func TestImageDescriptorRoundTripAndOffsets(t *testing.T) {
	release := testDescriptor(t)
	want := imageDescriptorFromRelease(t, release, 0)
	raw, err := MarshalImageDescriptor(want)
	if err != nil {
		t.Fatal(err)
	}
	if string(raw[:8]) != "LUNARIMG" ||
		binary.LittleEndian.Uint16(raw[8:10]) != 1 ||
		binary.LittleEndian.Uint16(raw[10:12]) != ImageDescriptorSize ||
		binary.LittleEndian.Uint32(raw[114:118]) != want.ImageSize {
		t.Fatal("image descriptor fields are not at their specified offsets")
	}
	got, err := ParseImageDescriptor(raw[:])
	if err != nil {
		t.Fatal(err)
	}
	if got != want {
		t.Fatalf("round trip mismatch: got %+v, want %+v", got, want)
	}
}

func TestS3ImageDescriptorRoundTripAndReleaseMatch(t *testing.T) {
	release := s3TestDescriptor(t)
	image := imageDescriptorFromRelease(t, release, 1)
	raw, err := MarshalImageDescriptor(image)
	if err != nil { t.Fatalf("marshal S3 image descriptor: %v", err) }
	parsed, err := ParseImageDescriptor(raw[:])
	if err != nil { t.Fatalf("parse S3 image descriptor: %v", err) }
	if parsed != image { t.Fatalf("S3 image descriptor round trip mismatch: got %+v want %+v", parsed, image) }
	if err := MatchImageDescriptor(release, parsed, 1); err != nil { t.Fatalf("matching S3 release rejected: %v", err) }
}

func TestImageDescriptorRejectsCorruption(t *testing.T) {
	raw, err := MarshalImageDescriptor(imageDescriptorFromRelease(t, testDescriptor(t), 0))
	if err != nil {
		t.Fatal(err)
	}
	tests := []struct {
		name string
		mutate func([]byte)
	}{
		{"magic", func(b []byte) { b[0] ^= 1 }},
		{"schema", func(b []byte) { b[8] = 2 }},
		{"length", func(b []byte) { b[10] = 0 }},
		{"descriptor data", func(b []byte) { b[12] ^= 1 }},
		{"reserved", func(b []byte) { b[122] = 1 }},
		{"crc", func(b []byte) { b[118] ^= 1 }},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			candidate := raw
			tt.mutate(candidate[:])
			if _, err := ParseImageDescriptor(candidate[:]); !errors.Is(err, ErrImageDescriptor) {
				t.Fatalf("got %v, want ErrImageDescriptor", err)
			}
		})
	}
	if _, err := ParseImageDescriptor(raw[:ImageDescriptorSize-1]); err == nil {
		t.Fatal("truncated image descriptor accepted")
	}
}

func TestMatchImageDescriptorRequiresExactReleaseIdentity(t *testing.T) {
	release := testDescriptor(t)
	image := imageDescriptorFromRelease(t, release, 1)
	if err := MatchImageDescriptor(release, image, 1); err != nil {
		t.Fatalf("matching slot B descriptor rejected: %v", err)
	}
	if err := MatchImageDescriptor(release, image, 0); !errors.Is(err, ErrImageDescriptor) {
		t.Fatalf("wrong slot size accepted: %v", err)
	}
	image.ReleaseChannel = ChannelStable
	if err := MatchImageDescriptor(release, image, 1); !errors.Is(err, ErrImageDescriptor) {
		t.Fatalf("wrong release channel accepted: %v", err)
	}
	image = imageDescriptorFromRelease(t, release, 1)
	image.BoardID[0] ^= 1
	if err := MatchImageDescriptor(release, image, 1); !errors.Is(err, ErrImageDescriptor) {
		t.Fatalf("wrong board identity accepted: %v", err)
	}
	if err := MatchImageDescriptor(release, image, 2); !errors.Is(err, ErrImageDescriptor) {
		t.Fatalf("invalid slot accepted: %v", err)
	}
}
