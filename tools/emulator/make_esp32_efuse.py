#!/usr/bin/env python3
"""Create an ESP32 eFuse image for esp-emu matching the Moon Lamp dev board.

This writes a host-side emulator fixture only. It never connects to or programs
physical hardware. The package ID and wafer revision mirror the detected
ESP32-D0WD-V3 revision 3.1 board profile.
"""

import argparse
import struct
from pathlib import Path


def mac_crc8(mac: bytes) -> int:
    crc = 0
    for value in mac:
        crc ^= value
        for _ in range(8):
            crc = (crc >> 1) ^ 0x8C if crc & 1 else crc >> 1
    return crc


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("-o", "--output", required=True, type=Path)
    parser.add_argument("--mac", default="24:0A:C4:00:00:01")
    args = parser.parse_args()

    try:
        mac = bytes(int(part, 16) for part in args.mac.split(":"))
    except ValueError as exc:
        raise SystemExit(f"invalid MAC address: {args.mac}") from exc
    if len(mac) != 6:
        raise SystemExit("MAC address must contain six colon-separated bytes")

    # ESP32 eFuse file layout used by esp-emu: seven BLK0 words followed by
    # three 32-byte blocks (124 bytes total).
    words = [0] * 7
    words[1] = int.from_bytes(mac[2:6], "big")
    words[2] = (mac_crc8(mac) << 16) | int.from_bytes(mac[0:2], "big")

    # EFUSE_BLK0_RDATA3: package ID 1 (D0WD-V3) and major wafer revision 3.
    words[3] = (1 << 9) | (1 << 15)
    # Factory calibration defaults used by Espressif's esp-emu fixture.
    words[4] = 53 | (0b10000 << 8)
    # EFUSE_BLK0_RDATA5: minor wafer revision 1 and revision-3 marker.
    words[5] = (1 << 20) | (1 << 24)

    image = struct.pack("<7I", *words) + bytes(3 * 32)
    if len(image) != 124:
        raise AssertionError(f"unexpected ESP32 eFuse image size: {len(image)}")

    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_bytes(image)
    print(f"Wrote emulator-only ESP32 rev 3.1 / package ID 1 eFuse image: {args.output}")


if __name__ == "__main__":
    main()
