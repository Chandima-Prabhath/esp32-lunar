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
	}, "latest/metadata.bin", dst[:])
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

