package app

import "testing"

func TestParseBrightness(t *testing.T) {
	tests := []struct {
		input string
		want  uint8
		ok    bool
	}{
		{"0", 0, true},
		{"65", 65, true},
		{"100", 100, true},
		{"101", 0, false},
		{"", 0, false},
		{"-1", 0, false},
		{"1.5", 0, false},
		{"9999", 0, false},
	}
	for _, test := range tests {
		got, ok := parseBrightness([]byte(test.input))
		if got != test.want || ok != test.ok {
			t.Errorf("parseBrightness(%q) = (%d, %v), want (%d, %v)", test.input, got, ok, test.want, test.ok)
		}
	}
}

func TestParseScene(t *testing.T) {
	tests := []struct {
		input string
		want  uint32
		ok    bool
	}{
		{"steady", sceneSteady, true},
		{"breathing", sceneBreath, true},
		{"pulse", scenePulse, true},
		{"rainbow", 0, false},
	}
	for _, test := range tests {
		got, ok := parseScene([]byte(test.input))
		if got != test.want || ok != test.ok {
			t.Errorf("parseScene(%q) = (%d, %v), want (%d, %v)", test.input, got, ok, test.want, test.ok)
		}
	}
}
