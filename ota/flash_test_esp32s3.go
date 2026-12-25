//go:build esp32s3 && esp32s3fixture

package ota

// ReadFlashFixture is available only to the S3 emulator fixture. It exercises
// the real ROM read path without exposing raw flash access in product builds.
func ReadFlashFixture(address uint32, destination []byte) error {
	return flashRead(address, destination)
}
