package ota

import (
	"errors"
	"io"
	"runtime"
)

// Fetcher opens one file below the update URL, for example "latest/manifest.txt".
type Fetcher func(path string) (io.ReadCloser, error)

var (
	errMetadataTooLarge = errors.New("OTA metadata exceeds its fixed buffer")
	errMetadataMalformed = errors.New("OTA metadata bundle has an invalid format")
)

// splitMetadataBundle validates the relay's uint16-LE length + manifest +
// 128-byte hexadecimal Ed25519 signature framing without allocating.
func splitMetadataBundle(bundle []byte) (manifest, signature []byte, err error) {
	if len(bundle) < 2+1+128 {
		return nil, nil, errMetadataMalformed
	}
	n := int(bundle[0]) | int(bundle[1])<<8
	if n == 0 || n > 256 || len(bundle) != 2+n+128 {
		return nil, nil, errMetadataMalformed
	}
	return bundle[2 : 2+n], bundle[2+n:], nil
}

// fetchSmall reads a complete, bounded metadata response into caller-owned
// storage. It rejects oversized responses without ReadAll, LimitReader, or an
// intermediate allocation. The response is always closed before returning.
func fetchSmall(fetch Fetcher, path string, dst []byte) (int, error) {
	r, err := fetch(path)
	if err != nil {
		return 0, err
	}
	n, readErr := readBounded(r, dst)
	closeErr := r.Close()
	// The response owns the just-closed TCP connection. Metadata is already in
	// caller-owned fixed storage, so collect now before the next dial allocates
	// another connection and its buffers.
	r = nil
	runtime.GC()
	if readErr != nil {
		return n, readErr
	}
	return n, closeErr
}

func readBounded(r io.Reader, dst []byte) (n int, err error) {
	for n < len(dst) {
		nr, readErr := r.Read(dst[n:])
		n += nr
		if readErr == io.EOF {
			return n, nil
		}
		if readErr != nil {
			return n, readErr
		}
		if nr == 0 {
			return n, io.ErrNoProgress
		}
	}
	var extra [1]byte
	nr, readErr := r.Read(extra[:])
	if nr != 0 {
		return n, errMetadataTooLarge
	}
	if readErr == io.EOF {
		return n, nil
	}
	if readErr != nil {
		return n, readErr
	}
	return n, io.ErrNoProgress
}
