package main

import (
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

const sampleFlashID = `esptool v5.5.0
Connected to ESP32 on /dev/ttyUSB0:
Chip type:          ESP32-D0WD-V3 (revision v3.1)
Features:           Wi-Fi, BT, Dual Core + LP Core, 240MHz
Crystal frequency:  40MHz
MAC:                6c:c8:40:56:d3:24
Flash Memory Information:
=========================
Manufacturer: 68
Device: 4016
Detected flash size: 4MB
Flash voltage set by a strapping pin: 3.3V
`

func TestParseFlashID(t *testing.T) {
	r, err := parseFlashID(sampleFlashID)
	if err != nil { t.Fatal(err) }
	if r.Device.ChipVariant != "ESP32-D0WD-V3" || r.Device.SiliconRevision != "3.1" {
		t.Fatalf("unexpected chip: %+v", r.Device)
	}
	if r.Device.CrystalMHz != 40 { t.Fatalf("crystal = %d", r.Device.CrystalMHz) }
	if r.Flash.CapacityBytes != 4*1024*1024 { t.Fatalf("flash bytes = %d", r.Flash.CapacityBytes) }
	if r.Flash.ManufacturerID != "0x68" || r.Flash.DeviceID != "0x4016" { t.Fatalf("flash IDs: %+v", r.Flash) }
	if strings.Contains(strings.ToLower(string(mustJSON(t, r))), "6c:c8:40") {
		t.Fatal("report leaked factory MAC")
	}
}

func TestParseFlashIDRejectsPartialOutput(t *testing.T) {
	if _, err := parseFlashID("Chip type: ESP32-D0WD-V3 (revision v3.1)\n"); err == nil {
		t.Fatal("expected incomplete flash identification to fail")
	}
}

func TestReadReportRejectsUnknownFields(t *testing.T) {
	path := filepath.Join(t.TempDir(), "report.json")
	if err := os.WriteFile(path, []byte(`{"schema_version":1,"unexpected":true}`), 0600); err != nil { t.Fatal(err) }
	if _, err := readReport(path); err == nil { t.Fatal("expected unknown field rejection") }
}

func TestReadReportRequiresCompleteIdentity(t *testing.T) {
	path := filepath.Join(t.TempDir(), "report.json")
	r := DiscoveryReport{SchemaVersion: 1}
	b, _ := json.Marshal(r)
	if err := os.WriteFile(path, b, 0600); err != nil { t.Fatal(err) }
	if _, err := readReport(path); err == nil { t.Fatal("expected incomplete report rejection") }
}

func mustJSON(t *testing.T, v any) []byte {
	t.Helper()
	b, err := json.Marshal(v)
	if err != nil { t.Fatal(err) }
	return b
}

func TestImportProfilesKeepsCrystalAsObservation(t *testing.T) {
	root := t.TempDir()
	reportPath := filepath.Join(root, "report.json")
	report := DiscoveryReport{
		SchemaVersion: reportSchemaVersion,
		Device: Device{ChipVariant: "ESP32-D0WD-V3", SiliconRevision: "3.1", CrystalMHz: 40},
		Flash: Flash{ManufacturerID: "0x68", DeviceID: "0x4016", CapacityBytes: 4 * 1024 * 1024, Voltage: "3.3V"},
	}
	data, err := json.Marshal(report)
	if err != nil { t.Fatal(err) }
	if err := os.WriteFile(reportPath, data, 0600); err != nil { t.Fatal(err) }

	outDir := filepath.Join(root, "generated")
	if err := importProfiles([]string{"--report", reportPath, "--board-id", "generic-esp32-devkit-30pin", "--out-dir", outDir}); err != nil { t.Fatal(err) }

	boardPath := filepath.Join(outDir, "boards", "generic-esp32-devkit-30pin", "board.yaml")
	boardData, err := os.ReadFile(boardPath)
	if err != nil { t.Fatal(err) }
	boardYAML := string(boardData)
	if !strings.Contains(boardYAML, "crystal_frequency_estimate_mhz: 40") {
		t.Fatalf("expected crystal estimate observation in generated board profile:\\n%s", boardYAML)
	}
	if strings.Contains(boardYAML, "crystal_frequency_mhz:") || strings.Contains(boardYAML, "crystal_confidence:") {
		t.Fatalf("esptool estimate must not become module configuration:\\n%s", boardYAML)
	}
	if !strings.Contains(boardYAML, "unverified:\\n  - module_crystal_frequency") {
		t.Fatalf("expected physical crystal frequency to remain unverified:\\n%s", boardYAML)
	}
}
