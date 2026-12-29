#!/usr/bin/env python3
"""Provision one development Wi-Fi record into nvs_product without ESP-IDF installed.

Uses Espressif's standalone NVS partition generator in an isolated temporary
Python target, plus esptool. No toolchain activation or persistent pip install.
"""
from __future__ import annotations

import argparse
import csv
import getpass
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

PARTITION_OFFSET = 0x379000
PARTITION_SIZE = 0x8000
NVS_GENERATOR_VERSION = "0.4.0"
RECORD_HEADER = b"MLWC\x01"


def encode_record(ssid: str, password: str) -> bytes:
    ssid_bytes = ssid.encode("utf-8")
    password_bytes = password.encode("utf-8")
    if not 1 <= len(ssid_bytes) <= 32:
        raise ValueError("SSID must be between 1 and 32 UTF-8 bytes.")
    if b"\x00" in ssid_bytes or b"\x00" in password_bytes:
        raise ValueError("SSID and password cannot contain NUL bytes.")
    if len(password_bytes) > 64:
        raise ValueError("Password must be at most 64 UTF-8 bytes.")
    if password_bytes and not (
        8 <= len(password_bytes) <= 63
        or (len(password_bytes) == 64 and re.fullmatch(rb"[0-9a-fA-F]{64}", password_bytes))
    ):
        raise ValueError("Use an open network, an 8-63 byte passphrase, or a 64-digit hexadecimal PSK.")
    return RECORD_HEADER + bytes((len(ssid_bytes), len(password_bytes))) + ssid_bytes + password_bytes


def write_nvs_csv(csv_path: Path, record_path: Path) -> None:
    """Write the exact three-row CSV schema consumed by Espressif's generator."""
    with csv_path.open("w", encoding="utf-8", newline="") as csv_file:
        writer = csv.writer(csv_file, lineterminator="\\n")
        writer.writerow(("key", "type", "encoding", "value"))
        writer.writerow(("product", "namespace", "", ""))
        writer.writerow(("wifi_v1", "file", "binary", str(record_path)))


def run(command: list[str], *, capture: bool = False, env: dict[str, str] | None = None) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        command,
        check=True,
        text=True,
        stdout=subprocess.PIPE if capture else None,
        stderr=subprocess.STDOUT if capture else None,
        env=env,
    )


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Write test Wi-Fi credentials to nvs_product only (classic ESP32, 4 MiB)."
    )
    parser.add_argument("--port", default="/dev/ttyUSB0", help="serial port (default: /dev/ttyUSB0)")
    args = parser.parse_args()

    ssid = input("Test Wi-Fi SSID: ")
    password = getpass.getpass("Wi-Fi password (blank for open network): ")
    try:
        record = encode_record(ssid, password)
    except (UnicodeEncodeError, ValueError) as error:
        parser.error(str(error))

    print()
    print("Target: classic ESP32, exactly 4 MiB flash")
    print(f"Partition: nvs_product at 0x{PARTITION_OFFSET:06x}, size 0x{PARTITION_SIZE:x} (32 KiB)")
    print("Operation: replace only this partition with the new product credential record.")
    print("No bootloader, partition table, OTA metadata, system NVS, full-chip erase, or eFuse is touched.")
    print("The current contents of nvs_product will be overwritten.")
    if input("Type WRITE to proceed: ") != "WRITE":
        print("Cancelled; no flash write was performed.")
        return 1

    with tempfile.TemporaryDirectory(prefix="moonlamp-wifi-") as temporary:
        temp = Path(temporary)
        python_target = temp / "python"
        record_path = temp / "wifi-record.bin"
        csv_path = temp / "nvs.csv"
        image_path = temp / "nvs_product.bin"
        record_path.write_bytes(record)
        write_nvs_csv(csv_path, record_path))

        print("Installing pinned flashing and NVS utilities into a temporary directory...")
        run([
            sys.executable, "-m", "pip", "install", "--disable-pip-version-check",
            "--quiet", "--target", str(python_target),
            "esptool==5.1.0",
            f"esp-idf-nvs-partition-gen=={NVS_GENERATOR_VERSION}",
        ])
        tool_env = os.environ.copy()
        tool_env["PYTHONPATH"] = str(python_target) + os.pathsep + tool_env.get("PYTHONPATH", "")
        version = run([sys.executable, "-m", "esptool", "version"], capture=True, env=tool_env)
        print(version.stdout.strip())
        run([
            sys.executable, "-m", "esp_idf_nvs_partition_gen", "generate",
            str(csv_path), str(image_path), hex(PARTITION_SIZE),
        ], env=tool_env)
        if image_path.stat().st_size != PARTITION_SIZE:
            raise RuntimeError("Generated NVS image does not match the 32 KiB partition size.")

        port = args.port
        flash_info = run([
            sys.executable, "-m", "esptool", "--chip", "esp32",
            "--port", port, "--baud", "115200", "flash-id",
        ], capture=True, env=tool_env)
        print(flash_info.stdout)
        if not re.search(r"Detected flash size:\s*4MB", flash_info.stdout, re.IGNORECASE):
            raise RuntimeError("Refusing to write: connected board did not report exactly 4 MiB flash.")

        print("Writing only nvs_product...")
        run([
            sys.executable, "-m", "esptool", "--chip", "esp32",
            "--port", port, "--baud", "460800", "write-flash",
            "--flash-mode", "dio", "--flash-freq", "40m", "--flash-size", "4MB",
            hex(PARTITION_OFFSET), str(image_path),
        ], env=tool_env)

    password = ""
    record = b""
    print("Credential partition written. Reset the board to let the firmware load the record.")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except subprocess.CalledProcessError as error:
        if error.stdout:
            print(error.stdout, file=sys.stderr)
        print("Provisioning failed; inspect the reported command result before retrying.", file=sys.stderr)
        raise SystemExit(1)
