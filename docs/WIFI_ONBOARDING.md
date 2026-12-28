# Customer Wi-Fi onboarding

## First-time setup

1. Power on the Moon Lamp. With no saved credentials, it starts a temporary WPA2-Personal setup network.
2. Join `MoonLamp-Setup-xxxxxx`; the six hexadecimal characters distinguish nearby lamps.
3. Enter the shared setup password: `moonlamp-setup`.
4. The phone should open the captive portal. If it does not, browse to `http://192.168.4.1/`.
5. Enter the customer's 2.4 GHz Wi-Fi SSID and WPA2-Personal password. The firmware accepts SSIDs up to 32 bytes and WPA2 passwords from 8 through 63 bytes.
6. The lamp switches to station mode, verifies association and DHCP, and only then persists the new credentials. The setup AP is disabled during normal operation.

## Recovery

If saved credentials stop working, the firmware retries station association with bounded exponential backoff. After five consecutive failed attempts, or if association succeeds but DHCP does not complete, it reopens the setup AP. Replacement credentials are persisted only after station association and DHCP succeed, so a failed replacement does not overwrite the last saved configuration.

After joining the customer's network, the dashboard is available at the unique `moonlamp-xxxxxx.local` hostname when mDNS is supported; the DHCP IP address remains the fallback.

## Security and limitations

- The setup AP uses WPA2-Personal, not an open network.
- The setup PSK is shared across all devices by product decision. Anyone who knows it and is within radio range can join while the setup AP is active. This is a deliberate simplicity/security trade-off, not per-device authentication.
- The setup AP is enabled only for first-time setup or recovery and is disabled after successful station association plus DHCP.
- Credentials are submitted over the temporary WPA2-protected local network and stored using the existing configuration journal. This implementation does not encrypt credentials at rest; that remains a production-readiness item.
- Only WPA2-Personal networks are supported. Enterprise and open Wi-Fi are not supported.
- A factory-reset / credential-erasure interaction has not yet been defined. The BOOT button remains assigned to its existing OTA behavior.
- Captive-portal auto-detection varies by phone and operating system. The manual URL is `http://192.168.4.1/`.

This is engineering firmware on the `experimental` branch, not a production release or a substitute for physical qualification.