//go:build esp32s3

package portal

import (
	"errors"
	"time"

	"esp32-wifi/ota"
)

// The S3 access-point/DHCP/DNS backend is not implemented yet. Never expose
// an incomplete setup portal as if it were functional.
func Run(ota.Config, time.Duration) error {
	return errors.New("ESP32-S3 Wi-Fi setup portal is not implemented")
}
