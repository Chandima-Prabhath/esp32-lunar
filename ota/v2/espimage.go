package v2

import (
	"bytes"
	"crypto/sha256"
	"encoding/binary"
	"errors"
	"io"
)

var ErrESP32Image = errors.New("invalid ESP32 application image")

type ImageReaderAt interface {
	ReadAt(p []byte, off int64) (int, error)
}

func readImageExact(r ImageReaderAt, offset uint32, dst []byte) error {
	n, err := r.ReadAt(dst, int64(offset))
	if n != len(dst) || (err != nil && err != io.EOF) {
		return ErrESP32Image
	}
	return nil
}

func imageRange(addr, length, low, high uint32) bool {
	return addr >= low && addr < high && length <= high-addr
}

// ValidateESP32ImagePrefix validates the header and embedded compatibility
// descriptor before an inactive flash slot is erased.
func ValidateESP32ImagePrefix(prefix []byte, imageSize uint32) (ImageDescriptor, error) {
	if len(prefix) < ImagePrefixSize || imageSize < ImagePrefixSize ||
		imageSize > MaxImageSize || prefix[0] != 0xE9 ||
		prefix[1] == 0 || prefix[1] > 16 {
		return ImageDescriptor{}, ErrESP32Image
	}
	descriptor, err := ParseImageDescriptor(prefix[ImageDescriptorOffset:ImagePrefixSize])
	if err != nil || descriptor.ImageSize != imageSize {
		return ImageDescriptor{}, ErrESP32Image
	}
	return descriptor, nil
}

// ValidateESP32Image checks the embedded descriptor, segment bounds, entry
// point, ESP XOR checksum, and appended SHA-256 without loading the whole
// image into RAM. The caller supplies a bounded flash/file reader.
func ValidateESP32Image(r ImageReaderAt, imageSize uint32) (ImageDescriptor, error) {
	var prefix [ImagePrefixSize]byte
	if imageSize < ImagePrefixSize || readImageExact(r, 0, prefix[:]) != nil {
		return ImageDescriptor{}, ErrESP32Image
	}
	descriptor, err := ValidateESP32ImagePrefix(prefix[:], imageSize)
	if err != nil {
		return ImageDescriptor{}, err
	}
	header := prefix[:24]
	entry := binary.LittleEndian.Uint32(header[4:8])
	offset := uint32(ImagePrefixSize)
	checksum := byte(0xEF)
	entryFound := false
	var chunk [512]byte
	for segment := 0; segment < int(header[1]); segment++ {
		var segmentHeader [8]byte
		if offset > imageSize || uint32(len(segmentHeader)) > imageSize-offset ||
			readImageExact(r, offset, segmentHeader[:]) != nil {
			return ImageDescriptor{}, ErrESP32Image
		}
		address := binary.LittleEndian.Uint32(segmentHeader[0:4])
		length := binary.LittleEndian.Uint32(segmentHeader[4:8])
		offset += 8
		if address&3 != 0 || length == 0 || length&3 != 0 ||
			length > MaxImageSize || offset > imageSize || length > imageSize-offset {
			return ImageDescriptor{}, ErrESP32Image
		}
		inIRAM := imageRange(address, length, 0x40080000, 0x400A0000)
		inDRAM := imageRange(address, length, 0x3FFB0000, 0x3FFE0000)
		if !inIRAM && !inDRAM {
			return ImageDescriptor{}, ErrESP32Image
		}
		if inIRAM && entry >= address && entry-address < length {
			entryFound = true
		}
		remaining := length
		for remaining > 0 {
			n := uint32(len(chunk))
			if remaining < n {
				n = remaining
			}
			if readImageExact(r, offset, chunk[:n]) != nil {
				return ImageDescriptor{}, ErrESP32Image
			}
			for _, value := range chunk[:n] {
				checksum ^= value
			}
			offset += n
			remaining -= n
		}
	}
	if !entryFound {
		return ImageDescriptor{}, ErrESP32Image
	}

	checksumEnd := (offset + 16) &^ 15
	if checksumEnd < offset || checksumEnd > imageSize || imageSize-checksumEnd < sha256.Size {
		return ImageDescriptor{}, ErrESP32Image
	}
	var checksumByte [1]byte
	if readImageExact(r, checksumEnd-1, checksumByte[:]) != nil || checksumByte[0] != checksum {
		return ImageDescriptor{}, ErrESP32Image
	}

	hash := sha256.New()
	for offset := uint32(0); offset < checksumEnd; {
		n := uint32(len(chunk))
		if checksumEnd-offset < n {
			n = checksumEnd - offset
		}
		if readImageExact(r, offset, chunk[:n]) != nil {
			return ImageDescriptor{}, ErrESP32Image
		}
		_, _ = hash.Write(chunk[:n])
		offset += n
	}
	var calculated [sha256.Size]byte
	hash.Sum(calculated[:0])
	var appended [sha256.Size]byte
	if readImageExact(r, checksumEnd, appended[:]) != nil || !bytes.Equal(calculated[:], appended[:]) {
		return ImageDescriptor{}, ErrESP32Image
	}
	return descriptor, nil
}
