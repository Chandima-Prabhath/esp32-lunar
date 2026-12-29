#!/usr/bin/env python3
"""Validate the generated ESP-IDF partition table and image budgets."""

import csv
import os
from pathlib import Path
import subprocess
import sys

PROJECT = Path(__file__).resolve().parent.parent
BUILD = PROJECT / "build"
PARTITION_TABLE = BUILD / "partition_table" / "partition-table.bin"
APP_IMAGE = BUILD / "esp32_lunar.bin"
BOOTLOADER_IMAGE = BUILD / "bootloader" / "bootloader.bin"
FLASH_BYTES = 4 * 1024 * 1024
SECURE_BOOT_V2_BOOTLOADER_LIMIT = 48 * 1024
UNALLOCATED_FLASH_BYTES = 504 * 1024

# (type, subtype, offset, size, flags)
EXPECTED = {
    "nvs": ("data", "nvs", 0x11000, 24 * 1024, ""),
    "otadata": ("data", "ota", 0x17000, 8 * 1024, ""),
    "phy_init": ("data", "phy", 0x19000, 4 * 1024, ""),
    "ota_0": ("app", "ota_0", 0x20000, 1700 * 1024, ""),
    "ota_1": ("app", "ota_1", 0x1D0000, 1700 * 1024, ""),
    "nvs_product": ("data", "nvs", 0x379000, 32 * 1024, ""),
    "nvs_keys": ("data", "nvs_keys", 0x381000, 4 * 1024, "encrypted"),
}


def fail(message: str) -> None:
    raise SystemExit(f"Partition/build validation failed: {message}")


def parse_size(value: str) -> int:
    value = value.strip()
    if value.lower().endswith("k"):
        return int(value[:-1], 0) * 1024
    if value.lower().endswith("m"):
        return int(value[:-1], 0) * 1024 * 1024
    return int(value, 0)


def main() -> None:
    idf_path = os.environ.get("IDF_PATH")
    if not idf_path:
        fail("IDF_PATH is not set")

    for path in (PARTITION_TABLE, APP_IMAGE, BOOTLOADER_IMAGE):
        if not path.is_file():
            fail(f"expected build output does not exist: {path.relative_to(PROJECT)}")

    generator = Path(idf_path) / "components" / "partition_table" / "gen_esp32part.py"
    command = [
        sys.executable, str(generator), "-q",
        "--offset", "0x10000",
        "--primary-bootloader-offset", "0x1000",
        "--flash-size", "4MB",
        "--", str(PARTITION_TABLE),
    ]
    result = subprocess.run(command, check=True, capture_output=True, text=True)

    partitions = {}
    for row in csv.reader(result.stdout.splitlines()):
        if not row or row[0].lstrip().startswith("#"):
            continue
        if len(row) < 5:
            fail(f"malformed partition row: {row}")
        name, kind, subtype, offset, size = (field.strip() for field in row[:5])
        flags = row[5].strip() if len(row) > 5 else ""
        if name in partitions:
            fail(f"duplicate partition name: {name}")
        partitions[name] = (kind, subtype, int(offset, 0), parse_size(size), flags)

    if partitions != EXPECTED:
        fail(f"generated partition geometry/flags differ from the reviewed 4 MiB layout: {partitions!r}")

    ordered = sorted(
        ((offset, offset + size, name) for name, (_, _, offset, size, _) in partitions.items())
    )
    for previous, current in zip(ordered, ordered[1:]):
        if previous[1] > current[0]:
            fail(f"partitions overlap: {previous[2]} and {current[2]}")

    flash_end = max(end for _, end, _ in ordered)
    if flash_end > FLASH_BYTES:
        fail(f"partition table extends beyond 4 MiB flash: end={flash_end:#x}")
    reserve = FLASH_BYTES - flash_end
    if reserve != UNALLOCATED_FLASH_BYTES:
        fail(f"unallocated flash reserve changed: expected {UNALLOCATED_FLASH_BYTES:#x}, got {reserve:#x}")

    app_size = APP_IMAGE.stat().st_size
    bootloader_size = BOOTLOADER_IMAGE.stat().st_size
    slot_size = EXPECTED["ota_0"][3]
    if app_size > slot_size:
        fail(f"application image ({app_size} bytes) exceeds OTA slot ({slot_size} bytes)")
    if bootloader_size > SECURE_BOOT_V2_BOOTLOADER_LIMIT:
        fail(
            "bootloader exceeds the 48 KiB Secure Boot V2 size ceiling "
            f"before signature allowance: {bootloader_size} bytes"
        )

    print("Generated 4 MiB partition table validated:")
    for name, (kind, subtype, offset, size, flags) in partitions.items():
        suffix = f" flags={flags}" if flags else ""
        print(f"  {name:12s} {kind:4s}/{subtype:8s} offset={offset:#08x} size={size // 1024:4d} KiB{suffix}")
    print(f"Application image: {app_size:,} bytes; OTA slot headroom: {slot_size - app_size:,} bytes")
    print(
        f"Bootloader image: {bootloader_size:,} bytes; "
        f"48 KiB Secure Boot V2 ceiling headroom: "
        f"{SECURE_BOOT_V2_BOOTLOADER_LIMIT - bootloader_size:,} bytes"
    )
    print(f"Highest partition end: {flash_end:#x} of {FLASH_BYTES:#x} bytes")
    print(f"Unallocated flash reserve: {reserve // 1024} KiB")


if __name__ == "__main__":
    main()
