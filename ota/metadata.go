package ota

import (
	"errors"
	"io"
)

// Fetcher opens one file below the update URL, for example "latest/manifest.txt".
type Fetcher func(path string) (io.ReadCloser, error)

var errMetadataTooLarge = errors.New("OTA metadata exceeds its fixed buffer")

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
