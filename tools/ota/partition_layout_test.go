package main

import (
	"encoding/csv"
	"os"
	"strconv"
	"strings"
	"testing"
)

func TestAntiRollbackCandidatePartitionTable(t *testing.T) {
	const path = "../../firmware/rust/boards/partitions/esp32-4mb-antirollback-candidate.csv"
	file, err := os.Open(path)
	if err != nil {
		t.Fatal(err)
	}
	defer file.Close()

	reader := csv.NewReader(file)
	reader.Comment = '#'
	reader.TrimLeadingSpace = true
	seen := map[string]bool{}
	type region struct {
		name string
		start uint64
		end uint64
	}
	var regions []region
	var otaSlots []region
	for {
		record, err := reader.Read()
		if err != nil {
			if err.Error() == "EOF" { break }
			t.Fatal(err)
		}
		if len(record) < 5 { t.Fatalf("malformed partition row: %#v", record) }
		name, kind, subtype := strings.TrimSpace(record[0]), strings.TrimSpace(record[1]), strings.TrimSpace(record[2])
		if seen[name] { t.Fatalf("duplicate partition %q", name) }
		seen[name] = true
		if kind == "app" && (subtype == "factory" || subtype == "test") {
			t.Fatalf("eFuse anti-rollback candidate must not contain %s app partition", subtype)
		}
		offset, err := strconv.ParseUint(strings.TrimSpace(record[3]), 0, 32)
		if err != nil { t.Fatalf("%s offset: %v", name, err) }
		size, err := strconv.ParseUint(strings.TrimSpace(record[4]), 0, 32)
		if err != nil || size == 0 { t.Fatalf("%s size invalid: %q", name, record[4]) }
		end := offset + size
		if end > 4*1024*1024 || end < offset { t.Fatalf("%s exceeds 4 MiB flash", name) }
		if offset%0x1000 != 0 { t.Fatalf("%s offset is not sector aligned", name) }
		current := region{name: name, start: offset, end: end}
		regions = append(regions, current)
		if kind == "app" { otaSlots = append(otaSlots, current) }
	}
	if len(otaSlots) != 2 || otaSlots[0].name != "ota_0" || otaSlots[1].name != "ota_1" {
		t.Fatalf("expected exactly ota_0 and ota_1, got %#v", otaSlots)
	}
	if otaSlots[0].start != 0x20000 || otaSlots[1].start != 0x1D0000 ||
		otaSlots[0].end != otaSlots[1].start || otaSlots[1].end != 0x380000 {
		t.Fatalf("unexpected OTA slot geometry: %#v", otaSlots)
	}
	if otaSlots[0].end-otaSlots[0].start != otaSlots[1].end-otaSlots[1].start {
		t.Fatal("OTA slots must have equal capacity")
	}
	for i, a := range regions {
		for _, b := range regions[i+1:] {
			if a.start < b.end && b.start < a.end {
				t.Fatalf("partitions %s and %s overlap", a.name, b.name)
			}
		}
	}
	if !seen["otadata"] || !seen["lunar_cfg"] {
		t.Fatal("candidate layout must retain OTA selection data and Moon Lamp configuration")
	}
}
