// Package boardprofile loads and validates the canonical board OTA identity.
package boardprofile

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"go/format"
	"io"
	"os"
	"strings"
)

type Profile struct {
	SchemaVersion uint32 `json:"schema_version"`
	Platform string `json:"platform"`
	Status string `json:"profile_status"`
	ProductID string `json:"product_id"`
	BoardID string `json:"board_id"`
	HardwareRevisionMin uint16 `json:"hardware_revision_min"`
	HardwareRevisionMax uint16 `json:"hardware_revision_max"`
	MCUFamily string `json:"mcu_family"`
	MCUFamilyID uint8 `json:"mcu_family_id"`
	MCUVariant string `json:"mcu_variant"`
	MCUVariantID uint16 `json:"mcu_variant_id"`
	MCURevisionMin uint16 `json:"mcu_revision_min"`
	MCURevisionMax uint16 `json:"mcu_revision_max"`
	FlashCapacityBytes uint32 `json:"flash_capacity_bytes"`
	ESPToolFlashSize string `json:"esptool_flash_size"`
	FlashSectorSizeBytes uint32 `json:"flash_sector_size_bytes"`
	BootloaderOffset uint32 `json:"bootloader_offset"`
	BootStateOffset uint32 `json:"boot_state_offset"`
	ConfigOffset uint32 `json:"config_offset"`
	SlotAOffset uint32 `json:"slot_a_offset"`
	SlotBOffset uint32 `json:"slot_b_offset"`
	SlotSizeBytes uint32 `json:"slot_size_bytes"`
	FlashDataOffsetBytes uint32 `json:"flash_data_offset_bytes"`
	FlashDataSizeBytes uint32 `json:"flash_data_size_bytes"`
	FlashLayoutID string `json:"flash_layout_id"`
	BootloaderABI uint16 `json:"bootloader_abi"`
	ReleaseChannel string `json:"release_channel"`
	TinyGoTarget string `json:"tinygo_target"`
}

func validID(value string, max int) bool {
	if len(value) == 0 || len(value) > max || value[0] == '-' || value[len(value)-1] == '-' {
		return false
	}
	lastHyphen := false
	for i := 0; i < len(value); i++ {
		c := value[i]
		hyphen := c == '-'
		if !hyphen && !(c >= 'a' && c <= 'z') && !(c >= '0' && c <= '9') {
			return false
		}
		if hyphen && lastHyphen {
			return false
		}
		lastHyphen = hyphen
	}
	return true
}

func (p Profile) Validate() error {
	if p.SchemaVersion != 2 {
		return fmt.Errorf("unsupported board profile schema %d", p.SchemaVersion)
	}
	if p.Status != "candidate" && p.Status != "verified" {
		return errors.New("profile_status must be candidate or verified")
	}
	if !validID(p.ProductID, 24) || !validID(p.BoardID, 32) || !validID(p.FlashLayoutID, 24) {
		return errors.New("product_id, board_id, or flash_layout_id is invalid")
	}
	if p.HardwareRevisionMax != p.HardwareRevisionMin {
		return errors.New("a board profile must identify one exact PCB hardware revision")
	}
	if !validID(p.TinyGoTarget, 64) {
		return errors.New("tinygo_target is missing or invalid")
	}
	switch p.Platform {
	case "esp32":
		if p.MCUFamily != "esp32" || p.MCUFamilyID != 1 ||
			p.MCUVariant != "esp32-d0wd-v3" || p.MCUVariantID != 1 {
			return errors.New("classic ESP32 platform requires the ESP32-D0WD-V3 MCU identity")
		}
	case "esp32s3":
		if p.MCUFamily != "esp32s3" || p.MCUFamilyID != 2 {
			return errors.New("ESP32-S3 platform requires the ESP32-S3 MCU family")
		}
		validVariant := (p.MCUVariant == "esp32-s3" && p.MCUVariantID == 1) ||
			(p.MCUVariant == "esp32-s3r8" && p.MCUVariantID == 2)
		if !validVariant {
			return errors.New("ESP32-S3 platform requires a recognized silicon package variant")
		}
	default:
		return errors.New("platform must be esp32 or esp32s3")
	}
	if p.MCURevisionMax < p.MCURevisionMin || p.FlashCapacityBytes == 0 || p.BootloaderABI == 0 {
		return errors.New("invalid MCU revision range, flash capacity, or bootloader ABI")
	}
	expectedESPToolSize := map[uint32]string{
		1 << 20: "1MB", 2 << 20: "2MB", 4 << 20: "4MB",
		8 << 20: "8MB", 16 << 20: "16MB", 32 << 20: "32MB",
	}[p.FlashCapacityBytes]
	if expectedESPToolSize == "" || p.ESPToolFlashSize != expectedESPToolSize {
		return errors.New("esptool_flash_size does not match flash_capacity_bytes")
	}
	if p.Platform == "esp32s3" && (p.SlotAOffset%(64*1024) != 0 || p.SlotBOffset%(64*1024) != 0 || p.SlotSizeBytes%(64*1024) != 0) {
		return errors.New("ESP32-S3 OTA slots and slot size must be aligned to the 64 KiB flash MMU page")
	}
	if p.Platform == "esp32" && (p.FlashDataOffsetBytes != 0 || p.FlashDataSizeBytes != 0) {
		return errors.New("classic ESP32 profile must not declare the ESP32-S3 flash data partition")
	}
	if p.Platform == "esp32s3" {
		dataStart := uint64(p.FlashDataOffsetBytes)
		dataEnd := dataStart + uint64(p.FlashDataSizeBytes)
		slotBEnd := uint64(p.SlotBOffset) + uint64(p.SlotSizeBytes)
		if p.FlashDataOffsetBytes == 0 || p.FlashDataSizeBytes == 0 ||
			p.FlashDataOffsetBytes%(64*1024) != 0 || p.FlashDataSizeBytes%(64*1024) != 0 ||
			dataStart < slotBEnd || dataEnd > uint64(p.FlashCapacityBytes) || dataEnd > 16*1024*1024 {
			return errors.New("ESP32-S3 flash data partition must be 64 KiB aligned, follow both OTA slots, and fit the first 16 MiB of flash")
		}
	}
	if p.FlashSectorSizeBytes != 4096 ||
		p.BootloaderOffset%p.FlashSectorSizeBytes != 0 ||
		p.BootStateOffset%p.FlashSectorSizeBytes != 0 ||
		p.ConfigOffset%p.FlashSectorSizeBytes != 0 ||
		p.SlotAOffset%p.FlashSectorSizeBytes != 0 ||
		p.SlotBOffset%p.FlashSectorSizeBytes != 0 ||
		p.SlotSizeBytes == 0 || p.SlotSizeBytes > 0x3E0000 || p.SlotSizeBytes%p.FlashSectorSizeBytes != 0 ||
		p.BootloaderOffset >= p.BootStateOffset ||
		uint64(p.BootStateOffset)+2*uint64(p.FlashSectorSizeBytes) > uint64(p.ConfigOffset) ||
		uint64(p.ConfigOffset)+uint64(p.FlashSectorSizeBytes) > uint64(p.SlotAOffset) ||
		uint64(p.SlotAOffset)+uint64(p.SlotSizeBytes) > uint64(p.SlotBOffset) ||
		uint64(p.SlotBOffset)+uint64(p.SlotSizeBytes) > uint64(p.FlashCapacityBytes) {
		return errors.New("flash layout is unaligned, overlapping, or exceeds flash capacity")
	}
	switch p.ReleaseChannel {
	case "development":
		// Candidate profiles are expected on the development channel.
	case "stable":
		if p.Status != "verified" || p.HardwareRevisionMin == 0 ||
			p.MCURevisionMin == 0 || strings.HasPrefix(p.BoardID, "generic-") {
			return errors.New("stable profiles must be verified, non-generic, and have a known hardware revision")
		}
	default:
		return errors.New("release_channel must be development or stable")
	}
	return nil
}

func Load(path string) (Profile, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return Profile{}, err
	}
	decoder := json.NewDecoder(bytes.NewReader(data))
	decoder.DisallowUnknownFields()
	var profile Profile
	if err := decoder.Decode(&profile); err != nil {
		return Profile{}, fmt.Errorf("decode board profile: %w", err)
	}
	var trailing any
	if err := decoder.Decode(&trailing); err != io.EOF {
		if err == nil {
			return Profile{}, errors.New("board profile contains trailing JSON")
		}
		return Profile{}, fmt.Errorf("invalid trailing board profile data: %w", err)
	}
	if err := profile.Validate(); err != nil {
		return Profile{}, err
	}
	return profile, nil
}

func (p Profile) GoSource() []byte {
	buildConstraint := p.Platform
	if p.Platform == "esp32" {
		// Keep the default classic identity available to host-side Go tests,
		// while excluding it from the ESP32-S3 application build.
		buildConstraint = "!esp32s3"
	}
	channel := "2"
	if p.ReleaseChannel == "stable" {
		channel = "1"
	}
	source := []byte(fmt.Sprintf(`//go:build %s

// Code generated from firmware-profile.json; DO NOT EDIT.
package ota

const (
	boardProfileProductID = %q
	boardProfilePlatform = %q
	boardProfileBoardID = %q
	boardProfileHardwareRevision = %d
	boardProfileHardwareRevisionMin = %d
	boardProfileHardwareRevisionMax = %d
	boardProfileMCUFamily = %d
	boardProfileMCUVariant = %d
	boardProfileMCURevisionMin = %d
	boardProfileMCURevisionMax = %d
	boardProfileFlashCapacityBytes = %d
	boardProfileSectorSize = %d
	boardProfileBootloaderOffset = %d
	boardProfileStateAddr = %d
	boardProfileConfigAddr = %d
	boardProfileSlotA = %d
	boardProfileSlotB = %d
	boardProfileSlotSize = %d
	boardProfileFlashLayoutID = %q
	boardProfileBootloaderABI = %d
	boardProfileReleaseChannel = %s
	boardProfileStateMagic = 0x3254534C
	boardProfileStateFormatVersion = 2
	boardProfileStateConfirmed = 0
	boardProfileStatePending = 1
	boardProfileStateTrying = 2
	boardProfileStateRecordSize = 32
	boardProfileImageDescriptorOffset = 24
	boardProfileImageDescriptorSize = 128
	boardProfileImagePrefixSize = 152
	boardProfileImageDescriptorCRCOffset = 118
	boardProfileImageDescriptorReservedOffset = 122
	boardProfileImageDescriptorReservedSize = 6
)

const (
	boardProfileFlashDataOffsetBytes = %d
	boardProfileFlashDataSizeBytes = %d
)
`, buildConstraint, p.ProductID, p.Platform, p.BoardID, p.HardwareRevisionMin, p.HardwareRevisionMin, p.HardwareRevisionMax, p.MCUFamilyID, p.MCUVariantID,
		p.MCURevisionMin, p.MCURevisionMax, p.FlashCapacityBytes,
		p.FlashSectorSizeBytes, p.BootloaderOffset, p.BootStateOffset, p.ConfigOffset,
		p.SlotAOffset, p.SlotBOffset, p.SlotSizeBytes, p.FlashLayoutID,
		p.BootloaderABI, channel, p.FlashDataOffsetBytes, p.FlashDataSizeBytes))
	formatted, err := format.Source(source)
	if err != nil {
		panic(fmt.Sprintf("format generated board identity: %v", err))
	}
	return formatted
}

// ShellEnv generates numeric flash layout variables for USB flashing scripts.
func (p Profile) ShellEnv() []byte {
	return []byte(fmt.Sprintf(`# Generated from firmware-profile.json; DO NOT EDIT.
MCU_PLATFORM=%s
FLASH_SECTOR_SIZE_BYTES=%d
ESPTOOL_FLASH_SIZE=%s
TINYGO_TARGET=%s
BOOTLOADER_OFFSET=%d
BOOT_STATE_OFFSET=%d
CONFIG_OFFSET=%d
SLOT_A_OFFSET=%d
SLOT_B_OFFSET=%d
SLOT_SIZE_BYTES=%d
FLASH_DATA_OFFSET_BYTES=%d
FLASH_DATA_SIZE_BYTES=%d
`, p.Platform, p.FlashSectorSizeBytes, p.ESPToolFlashSize, p.TinyGoTarget, p.BootloaderOffset, p.BootStateOffset, p.ConfigOffset,
		p.SlotAOffset, p.SlotBOffset, p.SlotSizeBytes, p.FlashDataOffsetBytes, p.FlashDataSizeBytes))
}

func (p Profile) CHeader() []byte {
	channel := 2
	if p.ReleaseChannel == "stable" {
		channel = 1
	}
	return []byte(fmt.Sprintf(`#ifndef LUNAR_BOARD_PROFILE_H
#define LUNAR_BOARD_PROFILE_H

#define DEVICE_PRODUCT_ID %q
#define DEVICE_MCU_PLATFORM %du
#define DEVICE_BOARD_ID %q
#define DEVICE_FLASH_LAYOUT_ID %q
#define DEVICE_HARDWARE_REVISION %du
#define DEVICE_HARDWARE_REVISION_MIN %du
#define DEVICE_HARDWARE_REVISION_MAX %du
#define DEVICE_MCU_FAMILY %du
#define DEVICE_MCU_VARIANT %du
#define DEVICE_MCU_REVISION_MIN %du
#define DEVICE_MCU_REVISION_MAX %du
#define DEVICE_FLASH_CAPACITY_BYTES %du
#define SECTOR %du
#define BOOTLOADER_OFFSET %du
#define STATE_ADDR %du
#define CONFIG_ADDR %du
#define SLOT_A %du
#define SLOT_B %du
#define SLOT_SIZE %du
#define DEVICE_FLASH_DATA_OFFSET_BYTES %du
#define DEVICE_FLASH_DATA_SIZE_BYTES %du
#define DEVICE_BOOTLOADER_ABI %du
#define DEVICE_RELEASE_CHANNEL %du
#define STATE_MAGIC 0x3254534Cu
#define STATE_FORMAT_VERSION 2u
#define STATE_RECORD_SIZE 32u
#define STATE_CONFIRMED 0u
#define STATE_PENDING 1u
#define STATE_TRYING 2u
#define OTA_IMAGE_DESCRIPTOR_OFFSET 24u
#define OTA_IMAGE_DESCRIPTOR_SIZE 128u
#define OTA_IMAGE_PREFIX_SIZE 152u
#define OTA_IMAGE_DESCRIPTOR_CRC_OFFSET 118u
#define OTA_IMAGE_DESCRIPTOR_RESERVED_OFFSET 122u
#define OTA_IMAGE_DESCRIPTOR_RESERVED_SIZE 6u

#endif
`, p.ProductID, map[string]int{"esp32": 1, "esp32s3": 2}[p.Platform], p.BoardID, p.FlashLayoutID, p.HardwareRevisionMin,
		p.HardwareRevisionMin, p.HardwareRevisionMax, p.MCUFamilyID, p.MCUVariantID,
		p.MCURevisionMin, p.MCURevisionMax, p.FlashCapacityBytes,
		p.FlashSectorSizeBytes, p.BootloaderOffset, p.BootStateOffset, p.ConfigOffset,
		p.SlotAOffset, p.SlotBOffset, p.SlotSizeBytes, p.FlashDataOffsetBytes, p.FlashDataSizeBytes, p.BootloaderABI, channel))
}
