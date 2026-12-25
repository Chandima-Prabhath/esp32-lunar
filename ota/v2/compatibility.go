package v2

import (
	"bytes"
	"errors"
)

var ErrIncompatible = errors.New("firmware release is incompatible with this device")
var ErrNotNewer = errors.New("firmware version is not newer than the installed version")

// DeviceIdentity is collected from the compiled board profile and runtime
// hardware detection. Fixed arrays avoid string conversion/allocation on-device.
type DeviceIdentity struct {
	ProductID [24]byte
	BoardID [32]byte
	HardwareRevision uint16
	HardwareRevisionMin uint16
	HardwareRevisionMax uint16
	MCUFamily uint8
	MCUVariant uint16
	MCURevision uint16
	MCURevisionMin uint16
	MCURevisionMax uint16
	FlashCapacityBytes uint32
	SlotSizeBytes uint32
	FlashLayoutID [24]byte
	BootloaderABI uint16
	ReleaseChannel Channel
	CurrentFirmwareVersion uint32
}

// CheckCompatibility applies the complete fail-closed device-side release
// policy. Unknown or absent identity fields are incompatible, never wildcards.
func CheckCompatibility(d Descriptor, device DeviceIdentity) error {
	if err := validate(d); err != nil {
		return err
	}
	if !bytes.Equal(d.ProductID[:], device.ProductID[:]) ||
		!bytes.Equal(d.BoardID[:], device.BoardID[:]) ||
		device.HardwareRevision < d.HardwareRevisionMin ||
		device.HardwareRevision > d.HardwareRevisionMax ||
		d.HardwareRevisionMin > d.HardwareRevisionMax ||
		d.HardwareRevisionMin > device.HardwareRevisionMin ||
		d.HardwareRevisionMax < device.HardwareRevisionMax ||
		d.MCUFamily != device.MCUFamily ||
		d.MCUVariant != device.MCUVariant ||
		device.MCURevision < d.MCURevisionMin ||
		device.MCURevision > d.MCURevisionMax ||
		d.MCURevisionMin > device.MCURevisionMin ||
		d.MCURevisionMax < device.MCURevisionMax ||
		device.FlashCapacityBytes < d.MinimumFlashBytes ||
		device.SlotSizeBytes == 0 ||
		d.ImageSize[0] > device.SlotSizeBytes ||
		d.ImageSize[1] > device.SlotSizeBytes ||
		!bytes.Equal(d.FlashLayoutID[:], device.FlashLayoutID[:]) ||
		d.RequiredBootloaderABI != device.BootloaderABI ||
		d.ReleaseChannel != device.ReleaseChannel {
		return ErrIncompatible
	}
	// Hardware revision zero is reserved for development/unknown hardware.
	if device.ReleaseChannel == ChannelStable &&
		(device.HardwareRevision == 0 || d.HardwareRevisionMin == 0) {
		return ErrIncompatible
	}
	if d.FirmwareVersion <= device.CurrentFirmwareVersion {
		return ErrNotNewer
	}
	return nil
}
