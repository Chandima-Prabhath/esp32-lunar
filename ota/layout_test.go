package ota

import "testing"

func TestConfigRoundTrip(t *testing.T) {
	want := Config{SSID: "my net", Password: "p=a&ss word", URL: "http://relay.example"}
	b, err := encodeConfig(want)
	if err != nil {
		t.Fatal(err)
	}
	// Flash reads return the whole buffer, erased bytes included.
	got, err := decodeConfig(append(b, 0xff, 0xff, 0xff, 0xff))
	if err != nil || got != want {
		t.Fatalf("got %+v, %v", got, err)
	}
	if _, err := encodeConfig(Config{SSID: "a\nurl=x"}); err == nil {
		t.Fatal("line break accepted")
	}
}
