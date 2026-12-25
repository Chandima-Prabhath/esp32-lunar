// Compile-time checks keep the application-facing OTA v2 format constants
// aligned with the values emitted into the bootloader C header.
package ota

import fwota "esp32-wifi/ota/v2"

var (
	_ [boardProfileImageDescriptorOffset - fwota.ImageDescriptorOffset]struct{}
	_ [fwota.ImageDescriptorOffset - boardProfileImageDescriptorOffset]struct{}
	_ [boardProfileImageDescriptorSize - fwota.ImageDescriptorSize]struct{}
	_ [fwota.ImageDescriptorSize - boardProfileImageDescriptorSize]struct{}
	_ [boardProfileImagePrefixSize - fwota.ImagePrefixSize]struct{}
	_ [fwota.ImagePrefixSize - boardProfileImagePrefixSize]struct{}
	_ [boardProfileImageDescriptorCRCOffset - fwota.ImageDescriptorCRCOffset]struct{}
	_ [fwota.ImageDescriptorCRCOffset - boardProfileImageDescriptorCRCOffset]struct{}
	_ [boardProfileImageDescriptorReservedOffset - fwota.ImageDescriptorReservedOffset]struct{}
	_ [fwota.ImageDescriptorReservedOffset - boardProfileImageDescriptorReservedOffset]struct{}
	_ [boardProfileImageDescriptorReservedSize - fwota.ImageDescriptorReservedSize]struct{}
	_ [fwota.ImageDescriptorReservedSize - boardProfileImageDescriptorReservedSize]struct{}
)
