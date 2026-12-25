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
