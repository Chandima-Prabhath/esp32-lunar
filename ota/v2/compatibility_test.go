package v2

import (
	"errors"
	"testing"
)

func matchingDevice(t *testing.T, d Descriptor) DeviceIdentity {
	t.Helper()
	var device DeviceIdentity
	device.ProductID = d.ProductID
	device.BoardID = d.BoardID
	device.HardwareRevision = 0
	device.HardwareRevisionMin = d.HardwareRevisionMin
	device.HardwareRevisionMax = d.HardwareRevisionMax
	device.MCUFamily = d.MCUFamily
	device.MCUVariant = d.MCUVariant
	device.MCURevision = d.MCURevisionMin
	device.MCURevisionMin = d.MCURevisionMin
	device.MCURevisionMax = d.MCURevisionMax
	device.FlashCapacityBytes = d.MinimumFlashBytes
	device.SlotSizeBytes = MaxImageSize
	device.FlashLayoutID = d.FlashLayoutID
	device.BootloaderABI = d.RequiredBootloaderABI
	device.ReleaseChannel = d.ReleaseChannel
	device.CurrentFirmwareVersion = d.FirmwareVersion - 1
	return device
}

func TestCheckCompatibilityAcceptsExactDevelopmentTarget(t *testing.T) {
	d := testDescriptor(t)
	device := matchingDevice(t, d)
	if err := CheckCompatibility(d, device); err != nil {
		t.Fatalf("matching target rejected: %v", err)
	}
}

func TestCheckCompatibilityAcceptsExactS3TargetAndRejectsClassicCrossTarget(t *testing.T) {
	d := s3TestDescriptor(t)
	device := matchingDevice(t, d)
	if err := CheckCompatibility(d, device); err != nil { t.Fatalf("matching S3 target rejected: %v", err) }
	device.MCUFamily = MCUFamilyESP32
	device.MCUVariant = MCUVariantESP32D0WDV3
	if err := CheckCompatibility(d, device); !errors.Is(err, ErrIncompatible) {
		t.Fatalf("S3 release accepted by classic ESP32 device: %v", err)
	}
	device = matchingDevice(t, d)
	d.MCUFamily = MCUFamilyESP32
	d.MCUVariant = MCUVariantESP32D0WDV3
	if err := CheckCompatibility(d, device); !errors.Is(err, ErrIncompatible) {
		t.Fatalf("classic ESP32 release accepted by S3 device: %v", err)
	}
}

func TestCheckCompatibilityRejectsEveryIdentityMismatch(t *testing.T) {
	d := testDescriptor(t)
	d.HardwareRevisionMin = 1
	d.HardwareRevisionMax = 3
	tests := []struct {
		name string
		mutate func(*DeviceIdentity)
	}{
		{"product", func(v *DeviceIdentity) { v.ProductID[0] ^= 1 }},
		{"board", func(v *DeviceIdentity) { v.BoardID[0] ^= 1 }},
		{"hardware below minimum", func(v *DeviceIdentity) { v.HardwareRevision = 0 }},
		{"MCU family", func(v *DeviceIdentity) { v.MCUFamily++ }},
		{"MCU variant", func(v *DeviceIdentity) { v.MCUVariant++ }},
		{"MCU revision below minimum", func(v *DeviceIdentity) { v.MCURevision-- }},
		{"insufficient flash", func(v *DeviceIdentity) { v.FlashCapacityBytes-- }},
		{"slot too small", func(v *DeviceIdentity) { v.SlotSizeBytes = d.ImageSize[0] - 1 }},
		{"flash layout", func(v *DeviceIdentity) { v.FlashLayoutID[0] ^= 1 }},
		{"bootloader ABI", func(v *DeviceIdentity) { v.BootloaderABI++ }},
		{"release channel", func(v *DeviceIdentity) { v.ReleaseChannel = ChannelStable }},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			device := matchingDevice(t, d)
			device.HardwareRevision = 2
			tt.mutate(&device)
			if err := CheckCompatibility(d, device); !errors.Is(err, ErrIncompatible) {
				t.Fatalf("got %v, want ErrIncompatible", err)
			}
		})
	}
}

func TestCheckCompatibilityRejectsDescriptorRangesOutsideProfile(t *testing.T) {
	d := testDescriptor(t)
	device := matchingDevice(t, d)
	d.HardwareRevisionMax++
	if err := CheckCompatibility(d, device); !errors.Is(err, ErrIncompatible) {
		t.Fatalf("broader hardware revision range accepted: %v", err)
	}
	d = testDescriptor(t)
	device = matchingDevice(t, d)
	d.MCURevisionMax++
	if err := CheckCompatibility(d, device); !errors.Is(err, ErrIncompatible) {
		t.Fatalf("broader MCU revision range accepted: %v", err)
	}
}

func TestCheckCompatibilityRequiresNewerFirmware(t *testing.T) {
	d := testDescriptor(t)
	device := matchingDevice(t, d)
	device.CurrentFirmwareVersion = d.FirmwareVersion
	if err := CheckCompatibility(d, device); !errors.Is(err, ErrNotNewer) {
		t.Fatalf("equal version: got %v, want ErrNotNewer", err)
	}
	device.CurrentFirmwareVersion++
	if err := CheckCompatibility(d, device); !errors.Is(err, ErrNotNewer) {
		t.Fatalf("older version: got %v, want ErrNotNewer", err)
	}
}

func TestCheckCompatibilityStableCannotTargetUnknownRevision(t *testing.T) {
	d := testDescriptor(t)
	d.ReleaseChannel = ChannelStable
	device := matchingDevice(t, d)
	device.ReleaseChannel = ChannelStable
	if err := CheckCompatibility(d, device); !errors.Is(err, ErrIncompatible) {
		t.Fatalf("stable release accepted unknown revision: %v", err)
	}
	d.HardwareRevisionMin = 1
	d.HardwareRevisionMax = 3
	device.HardwareRevision = 2
	device.HardwareRevisionMin = 1
	device.HardwareRevisionMax = 3
	device.CurrentFirmwareVersion = d.FirmwareVersion - 1
	if err := CheckCompatibility(d, device); err != nil {
		t.Fatalf("valid stable target rejected: %v", err)
	}
}
