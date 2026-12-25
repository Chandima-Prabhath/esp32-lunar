package boardprofile

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func developmentProfile() Profile {
	return Profile{
		SchemaVersion: 2,
		Platform: "esp32",
		Status: "candidate",
		ProductID: "moonlamp",
		BoardID: "generic-esp32-devkit-30pin",
		HardwareRevisionMin: 0,
		HardwareRevisionMax: 0,
		MCUFamily: "esp32",
		MCUFamilyID: 1,
		MCUVariant: "esp32-d0wd-v3",
		MCUVariantID: 1,
		MCURevisionMin: 301,
		MCURevisionMax: 301,
		FlashCapacityBytes: 4194304,
		ESPToolFlashSize: "4MB",
		FlashSectorSizeBytes: 4096,
		BootloaderOffset: 4096,
		BootStateOffset: 32768,
		ConfigOffset: 40960,
		SlotAOffset: 69632,
		SlotBOffset: 2101248,
		SlotSizeBytes: 1966080,
		FlashLayoutID: "lunar-esp32-ab-v1",
		BootloaderABI: 2,
		ReleaseChannel: "development",
		TinyGoTarget: "esp32-coreboard-v2",
	}
}

func TestDevelopmentProfileValidatesAndGeneratesBothTargets(t *testing.T) {
	p := developmentProfile()
	if err := p.Validate(); err != nil {
		t.Fatal(err)
	}
	goSource := string(p.GoSource())
	cHeader := string(p.CHeader())
	if !strings.HasPrefix(goSource, "//go:build !esp32s3\n\n") {
		t.Fatal("classic ESP32 generated source has no platform build constraint")
	}
	for _, want := range []string{
		"boardProfileBoardID",
		"boardProfilePlatform",
		`"esp32"`,
		`"generic-esp32-devkit-30pin"`,
		"boardProfileMCURevisionMin",
		"boardProfileFlashDataOffsetBytes = 0",
		"boardProfileFlashDataSizeBytes = 0",
		"boardProfileReleaseChannel",
	} {
		if !strings.Contains(goSource, want) {
			t.Fatalf("generated Go source missing %q", want)
		}
	}
	for _, want := range []string{
		`#define DEVICE_BOARD_ID "generic-esp32-devkit-30pin"`,
		"#define DEVICE_MCU_PLATFORM 1u",
		"#define DEVICE_MCU_REVISION_MIN 301u",
		"#define DEVICE_RELEASE_CHANNEL 2u",
		"#define SLOT_A 69632u",
		"#define DEVICE_FLASH_DATA_OFFSET_BYTES 0u",
		"#define DEVICE_FLASH_DATA_SIZE_BYTES 0u",
	} {
		if !strings.Contains(cHeader, want) {
			t.Fatalf("generated C header missing %q", want)
		}
	}
}

func TestShellLayoutMatchesProfile(t *testing.T) {
	env := string(developmentProfile().ShellEnv())
	for _, want := range []string{
		"MCU_PLATFORM=esp32",
		"ESPTOOL_FLASH_SIZE=4MB",
		"TINYGO_TARGET=esp32-coreboard-v2",
		"BOOT_STATE_OFFSET=32768",
		"SLOT_A_OFFSET=69632",
		"SLOT_B_OFFSET=2101248",
		"SLOT_SIZE_BYTES=1966080",
		"FLASH_DATA_OFFSET_BYTES=0",
		"FLASH_DATA_SIZE_BYTES=0",
	} {
		if !strings.Contains(env, want) {
			t.Fatalf("generated shell layout missing %q", want)
		}
	}
}

func TestESP32S3CandidateProfileValidatesAndSelectsPlatform(t *testing.T) {
	p := developmentProfile()
	p.Platform = "esp32s3"
	p.BoardID = "esp32-s3-devkitc-1-n16r8"
	p.MCUFamily = "esp32s3"
	p.MCUFamilyID = 2
	p.MCUVariant = "esp32-s3r8"
	p.MCUVariantID = 2
	p.MCURevisionMin = 0
	p.MCURevisionMax = 0
	p.FlashCapacityBytes = 16 * 1024 * 1024
	p.ESPToolFlashSize = "16MB"
	p.FlashLayoutID = "lunar-esp32s3-candidate"
	p.TinyGoTarget = "esp32s3-n16r8-devkit"
	p.SlotAOffset = 0x10000
	p.SlotBOffset = 0x1F0000
	p.FlashDataOffsetBytes = 0x400000
	p.FlashDataSizeBytes = 0x400000
	if err := p.Validate(); err != nil {
		t.Fatalf("candidate S3 profile rejected: %v", err)
	}
	if (!strings.HasPrefix(string(p.GoSource()), "//go:build esp32s3\n\n") ||
		!strings.Contains(string(p.GoSource()), "boardProfilePlatform") || !strings.Contains(string(p.GoSource()), `"esp32s3"`)) ||
		!strings.Contains(string(p.CHeader()), "#define DEVICE_MCU_PLATFORM 2u") ||
		!strings.Contains(string(p.CHeader()), "#define DEVICE_FLASH_DATA_OFFSET_BYTES 4194304u") ||
		!strings.Contains(string(p.CHeader()), "#define DEVICE_FLASH_DATA_SIZE_BYTES 4194304u") ||
		!strings.Contains(string(p.GoSource()), "boardProfileFlashDataOffsetBytes = 4194304") ||
		!strings.Contains(string(p.ShellEnv()), "FLASH_DATA_OFFSET_BYTES=4194304") ||
		!strings.Contains(string(p.ShellEnv()), "FLASH_DATA_SIZE_BYTES=4194304") ||
		!strings.Contains(string(p.ShellEnv()), "MCU_PLATFORM=esp32s3") {
		t.Fatal("generated artifacts do not select the ESP32-S3 platform")
	}
}

func TestESP32S3ProfileRequiresFlashMMUAlignedSlots(t *testing.T) {
	p := developmentProfile()
	p.Platform = "esp32s3"
	p.BoardID = "esp32-s3-devkitc-1-n16r8"
	p.MCUFamily = "esp32s3"
	p.MCUFamilyID = 2
	p.MCUVariant = "esp32-s3r8"
	p.MCUVariantID = 2
	p.MCURevisionMin = 0
	p.MCURevisionMax = 0
	p.FlashCapacityBytes = 16 * 1024 * 1024
	p.ESPToolFlashSize = "16MB"
	p.FlashLayoutID = "lunar-esp32s3-candidate"
	p.TinyGoTarget = "esp32s3-n16r8-devkit"
	p.SlotAOffset = 0x10000
	p.SlotBOffset = 0x1F0000
	p.FlashDataOffsetBytes = 0x400000
	p.FlashDataSizeBytes = 0x400000

	if err := p.Validate(); err != nil {
		t.Fatalf("64 KiB-aligned S3 candidate layout rejected: %v", err)
	}

	p.SlotAOffset = 0x11000
	if err := p.Validate(); err == nil {
		t.Fatal("S3 slot with only 4 KiB alignment accepted")
	}
	p.SlotAOffset = 0x10000
	p.SlotSizeBytes -= 4096
	if err := p.Validate(); err == nil {
		t.Fatal("S3 slot size not aligned to 64 KiB accepted")
	}
}

func TestESP32S3ProfileCanRepresentROMBootloaderAtZero(t *testing.T) {
	p := developmentProfile()
	p.Platform = "esp32s3"
	p.BoardID = "esp32-s3-devkitc-1-n16r8"
	p.MCUFamily = "esp32s3"
	p.MCUFamilyID = 2
	p.MCUVariant = "esp32-s3r8"
	p.MCUVariantID = 2
	p.MCURevisionMin = 0
	p.MCURevisionMax = 0
	p.FlashCapacityBytes = 16 * 1024 * 1024
	p.ESPToolFlashSize = "16MB"
	p.FlashLayoutID = "lunar-esp32s3-candidate"
	p.TinyGoTarget = "esp32s3-n16r8-devkit"
	p.SlotAOffset = 0x10000
	p.SlotBOffset = 0x1F0000
	p.FlashDataOffsetBytes = 0x400000
	p.FlashDataSizeBytes = 0x400000
	p.BootloaderOffset = 0

	if err := p.Validate(); err != nil {
		t.Fatalf("S3 profile with ROM bootloader offset 0 rejected: %v", err)
	}
	if p.BootloaderOffset != 0 {
		t.Fatal("test profile no longer represents the S3 ROM bootloader offset")
	}
}

func TestProfileRejectsPlatformAndMCUIdentityMismatch(t *testing.T) {
	p := developmentProfile()
	p.Platform = "esp32s3"
	if err := p.Validate(); err == nil {
		t.Fatal("classic ESP32 identity accepted on ESP32-S3 platform")
	}
	p = developmentProfile()
	p.Platform = "unknown"
	if err := p.Validate(); err == nil {
		t.Fatal("unknown platform accepted")
	}
}

func TestStableProfileRequiresVerifiedProductionBoard(t *testing.T) {
	p := developmentProfile()
	p.ReleaseChannel = "stable"
	if err := p.Validate(); err == nil {
		t.Fatal("candidate generic board accepted for stable release")
	}
	p.Status = "verified"
	p.BoardID = "moonlamp-rev-a"
	p.HardwareRevisionMin = 1
	p.HardwareRevisionMax = 1
	if err := p.Validate(); err != nil {
		t.Fatalf("verified production profile rejected: %v", err)
	}
}

func TestProfileRejectsOverlappingAndOversizedFlashLayout(t *testing.T) {
	p := developmentProfile()
	p.SlotBOffset = p.SlotAOffset
	if err := p.Validate(); err == nil {
		t.Fatal("overlapping A/B slots accepted")
	}
	p = developmentProfile()
	p.SlotBOffset = 0xFFFFFFF0
	p.SlotSizeBytes = 0x100
	p.FlashCapacityBytes = 0xFFFFFFFF
	if err := p.Validate(); err == nil {
		t.Fatal("overflowing slot end accepted")
	}
	p = developmentProfile()
	p.ESPToolFlashSize = "8MB"
	if err := p.Validate(); err == nil {
		t.Fatal("mismatched esptool flash size accepted")
	}
}

func TestLoadRejectsUnknownAndTrailingJSON(t *testing.T) {
	dir := t.TempDir()
	path := filepath.Join(dir, "profile.json")
	valid := `{"schema_version":2,"platform":"esp32","profile_status":"candidate","product_id":"moonlamp","board_id":"generic-esp32-devkit-30pin","hardware_revision_min":0,"hardware_revision_max":0,"mcu_family":"esp32","mcu_family_id":1,"mcu_variant":"esp32-d0wd-v3","mcu_variant_id":1,"mcu_revision_min":301,"mcu_revision_max":301,"flash_capacity_bytes":4194304,"esptool_flash_size":"4MB","flash_sector_size_bytes":4096,"bootloader_offset":4096,"boot_state_offset":32768,"config_offset":40960,"slot_a_offset":69632,"slot_b_offset":2101248,"slot_size_bytes":1966080,"flash_layout_id":"lunar-esp32-ab-v1","bootloader_abi":2,"release_channel":"development","tinygo_target":"esp32-coreboard-v2"}`
	for _, content := range []string{
		strings.TrimSuffix(valid, "}") + `,"unexpected":true}`,
		valid + ` {`,
		valid + ` {}`,
	} {
		if err := os.WriteFile(path, []byte(content), 0o600); err != nil {
			t.Fatal(err)
		}
		if _, err := Load(path); err == nil {
			t.Fatalf("accepted invalid profile data: %s", content)
		}
	}
	if err := os.WriteFile(path, []byte(valid), 0o600); err != nil {
		t.Fatal(err)
	}
	if _, err := Load(path); err != nil {
		t.Fatalf("valid profile rejected: %v", err)
	}
}


func TestESP32S3ProfileRequiresSafeFlashDataPartition(t *testing.T) {
	p := developmentProfile()
	p.Platform = "esp32s3"
	p.BoardID = "esp32-s3-devkitc-1-n16r8"
	p.MCUFamily = "esp32s3"
	p.MCUFamilyID = 2
	p.MCUVariant = "esp32-s3r8"
	p.MCUVariantID = 2
	p.MCURevisionMin = 0
	p.MCURevisionMax = 0
	p.FlashCapacityBytes = 16 * 1024 * 1024
	p.ESPToolFlashSize = "16MB"
	p.FlashLayoutID = "lunar-esp32s3-candidate"
	p.TinyGoTarget = "esp32s3-n16r8-devkit"
	p.SlotAOffset = 0x10000
	p.SlotBOffset = 0x1F0000
	p.FlashDataOffsetBytes = 0x400000
	p.FlashDataSizeBytes = 0x400000
	if err := p.Validate(); err != nil {
		t.Fatalf("valid candidate data partition rejected: %v", err)
	}

	p.FlashDataOffsetBytes = 0x3C0000
	if err := p.Validate(); err == nil {
		t.Fatal("flash data partition overlapping slot B accepted")
	}
	p.FlashDataOffsetBytes = 0x401000
	if err := p.Validate(); err == nil {
		t.Fatal("flash data partition with only 4 KiB alignment accepted")
	}
	p.FlashDataOffsetBytes = 0x400000
	p.FlashDataSizeBytes = 0x3FF000
	if err := p.Validate(); err == nil {
		t.Fatal("flash data partition size without 64 KiB alignment accepted")
	}
	p.FlashDataSizeBytes = 0x400000
	p.FlashDataOffsetBytes = 0xC00000
	p.FlashDataSizeBytes = 0x500000
	if err := p.Validate(); err == nil {
		t.Fatal("flash data partition extending beyond the 16 MiB MMU window accepted")
	}
}

func TestClassicProfileRejectsS3FlashDataPartition(t *testing.T) {
	p := developmentProfile()
	p.FlashDataOffsetBytes = 0x100000
	p.FlashDataSizeBytes = 0x100000
	if err := p.Validate(); err == nil {
		t.Fatal("classic ESP32 profile accepted an S3-specific flash data partition")
	}
}
