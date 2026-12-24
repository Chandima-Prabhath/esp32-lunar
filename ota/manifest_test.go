package ota

import (
	"errors"
	"io"
	"strings"
	"testing"
)

type trackedReadCloser struct {
	*strings.Reader
	closed bool
}

func (r *trackedReadCloser) Close() error {
	r.closed = true
	return nil
}

func TestFetchSmallBoundedAndCloses(t *testing.T) {
	body := &trackedReadCloser{Reader: strings.NewReader("manifest")}
	var dst [8]byte
	n, err := fetchSmall(func(path string) (io.ReadCloser, error) {
		if path != "latest/metadata.bin" {
			t.Fatalf("unexpected path %q", path)
		}
		return body, nil
	}, "latest/manifest.txt", dst[:])
	if err != nil || n != len(dst) || string(dst[:]) != "manifest" {
		t.Fatalf("n=%d body=%q err=%v", n, dst[:], err)
	}
	if !body.closed {
		t.Fatal("response was not closed")
	}
}

func TestFetchSmallRejectsOversizeAndCloses(t *testing.T) {
	body := &trackedReadCloser{Reader: strings.NewReader("too much")}
	var dst [3]byte
	_, err := fetchSmall(func(string) (io.ReadCloser, error) { return body, nil }, "x", dst[:])
	if !errors.Is(err, errMetadataTooLarge) {
		t.Fatalf("got %v, want metadata-too-large", err)
	}
	if !body.closed {
		t.Fatal("response was not closed")
	}
}

func TestParseManifest(t *testing.T) {
	const hashA = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
	const hashB = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210"
	input := "version=42\na.size=1234\na.sha256=" + hashA +
		"\nb.size=2345\nb.sha256=" + hashB + "\n"
	m, err := parseManifest([]byte(input))
	if err != nil {
		t.Fatal(err)
	}
	if m.version != 42 || m.size != [2]uint32{1234, 2345} {
		t.Fatalf("unexpected manifest: %+v", m)
	}
	if got := fmtHash(m.sum[0][:]); got != hashA {
		t.Fatalf("hash A = %s", got)
	}
	if got := fmtHash(m.sum[1][:]); got != hashB {
		t.Fatalf("hash B = %s", got)
	}
}

func TestParseManifestRejectsMalformedFields(t *testing.T) {
	const hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
	valid := "version=42\na.size=1234\na.sha256=" + hash +
		"\nb.size=2345\nb.sha256=" + hash + "\n"
	tests := []struct {
		name, input string
	}{
		{"duplicate", valid + "version=43\n"},
		{"unknown", valid + "extra=x\n"},
		{"missing", "version=42\n"},
		{"overflow", strings.Replace(valid, "version=42", "version=4294967296", 1)},
		{"bad hash", strings.Replace(valid, hash, "xyz", 1)},
		{"zero size", strings.Replace(valid, "a.size=1234", "a.size=0", 1)},
		{"too large", strings.Replace(valid, "b.size=2345", "b.size=1966081", 1)},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			if _, err := parseManifest([]byte(tt.input)); err == nil {
				t.Fatal("expected malformed manifest to be rejected")
			}
		})
	}
}

func fmtHash(b []byte) string {
	const digits = "0123456789abcdef"
	out := make([]byte, len(b)*2)
	for i, v := range b {
		out[2*i] = digits[v>>4]
		out[2*i+1] = digits[v&15]
	}
	return string(out)
}

func TestSplitMetadataBundle(t *testing.T) {
	manifest := []byte("version=7\n")
	bundle := make([]byte, 2+len(manifest)+128)
	bundle[0] = byte(len(manifest))
	copy(bundle[2:], manifest)
	copy(bundle[2+len(manifest):], strings.Repeat("a", 128))
	gotManifest, gotSignature, err := splitMetadataBundle(bundle)
	if err != nil {
		t.Fatal(err)
	}
	if string(gotManifest) != string(manifest) || len(gotSignature) != 128 {
		t.Fatalf("unexpected split: manifest=%q signature length=%d", gotManifest, len(gotSignature))
	}
}

func TestSplitMetadataBundleRejectsInvalidLength(t *testing.T) {
	for _, bundle := range [][]byte{
		nil,
		make([]byte, 2+1+127),
		make([]byte, 2+257+128),
	} {
		if _, _, err := splitMetadataBundle(bundle); err == nil {
			t.Fatalf("accepted invalid bundle of %d bytes", len(bundle))
		}
	}
}
