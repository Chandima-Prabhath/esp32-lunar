package ota

import (
	"encoding/binary"
	"hash/crc32"
	"testing"
)

func TestBootStateV2RoundTrip(t *testing.T) {
	want := bootState{seq: 0x12345678, active: 1, state: stateTrying, pending: 42, rejected: 41}
	encoded := want.encode()
	if binary.LittleEndian.Uint32(encoded[0:4]) != stateMagic ||
		binary.LittleEndian.Uint16(encoded[4:6]) != stateFormatVersion ||
		binary.LittleEndian.Uint16(encoded[6:8]) != stateLen {
		t.Fatal("boot-state version header is incorrect")
	}
	got, ok := decodeState(encoded[:])
	if !ok || got != want {
		t.Fatalf("decode = %+v, %v; want %+v", got, ok, want)
	}
}

func TestBootStateV2RejectsInvalidRecords(t *testing.T) {
	base := (bootState{seq: 1, active: 0, state: stateConfirmed, pending: 1}).encode()
	tests := []struct {
		name string
		mutate func([]byte)
	}{
		{"magic", func(b []byte) { b[0] ^= 1 }},
		{"version", func(b []byte) { b[4] = 1 }},
		{"record size", func(b []byte) { b[6] = 0 }},
		{"active slot", func(b []byte) { b[12] = 2 }},
		{"state", func(b []byte) { b[13] = 3 }},
		{"pending without version", func(b []byte) { b[13] = statePending; clear(b[16:20]); binary.LittleEndian.PutUint32(b[28:32], crc32.ChecksumIEEE(b[:28])) }},
		{"reserved byte", func(b []byte) { b[14] = 1 }},
		{"reserved word", func(b []byte) { b[24] = 1 }},
		{"CRC", func(b []byte) { b[28] ^= 1 }},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			raw := base
			tt.mutate(raw[:])
			if _, ok := decodeState(raw[:]); ok {
				t.Fatal("invalid boot-state record accepted")
			}
		})
	}
	if _, ok := decodeState(base[:stateLen-1]); ok {
		t.Fatal("truncated boot-state record accepted")
	}
	if _, ok := decodeState(append(base[:], 0)); ok {
		t.Fatal("boot-state record with trailing bytes accepted")
	}
}
