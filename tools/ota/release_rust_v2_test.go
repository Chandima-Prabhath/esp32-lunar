package main

import (
    "testing"
    "os"
    "bytes"
    "encoding/json"
)

func TestRustOTAProfileRejectsUnknownPCBRevisionForStable(t *testing.T) {
    profile := rustOTAProfile{
        SchemaVersion: 1, Platform: "esp32", Status: "hardware-confirmed",
        ProductID: "moonlamp", BoardID: "esp32-prototype",
        MCUFamilyID: 1, MCUVariantID: 1, MCURevisionMin: 301, MCURevisionMax: 301,
        FlashCapacityBytes: 4*1024*1024, SlotAOffset: 0x140000, SlotBOffset: 0x260000,
        SlotSizeBytes: 0x120000, FlashLayoutID: "lunar-esp32-idf-ab-v1",
        BootloaderABI: 2, ReleaseChannel: "development", ChipID: 0,
    }
    if err := profile.validate(); err != nil { t.Fatal(err) }
    profile.ReleaseChannel = "stable"
    if err := profile.validate(); err == nil { t.Fatal("stable profile accepted with unknown PCB revision") }
}

func TestRustOTAProfileFileIsConsistent(t *testing.T) {
    data, err := os.ReadFile("../../experiments/rust-esp32/boards/profiles/esp32-prototype.json")
    if err != nil { t.Fatal(err) }
    decoder := json.NewDecoder(bytes.NewReader(data))
    decoder.DisallowUnknownFields()
    var profile rustOTAProfile
    if err := decoder.Decode(&profile); err != nil { t.Fatal(err) }
    if err := profile.validate(); err != nil { t.Fatal(err) }
}
