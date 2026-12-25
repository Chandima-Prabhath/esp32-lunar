#!/usr/bin/env python3
"""Validate the pinned TinyGo ESP32-S3 ELF fixture's linker contract."""
import re
import subprocess
import sys

if len(sys.argv) != 2:
    raise SystemExit("usage: inspect_elf.py <fixture.elf>")

elf = sys.argv[1]

def readelf(*args):
    return subprocess.run(
        ["readelf", *args, elf],
        check=True,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
    ).stdout

header = readelf("-h")
if not re.search(r"Machine:\s+.*Xtensa", header, re.IGNORECASE):
    raise SystemExit("fixture ELF is not an Xtensa image")

program_headers = readelf("-lW")
for address, label in (("420", "IROM"), ("3c0", "DROM")):
    if not re.search(r"\b0x" + address + r"[0-9a-fA-F]{5}\b", program_headers):
        raise SystemExit(f"fixture ELF has no {label} load segment in the expected S3 window")

symbols_output = readelf("-sW")
symbol_names = [line.split()[-1] for line in symbols_output.splitlines() if line.strip() and re.match(r"\s*\d+: ", line)]
required = (
    "_irom_flash_addr",
    "_drom_flash_addr",
    "_irom_mmu_pages",
    "_drom_mmu_index",
    "_drom_mmu_pages",
    "__flash_data_phys",
    "_flash_data_mmu_index",
    "_flash_data_mmu_pages",
)
for name in required:
    count = symbol_names.count(name)
    if count != 1:
        raise SystemExit(f"expected exactly one {name} linker symbol, found {count}")

print("ESP32-S3 TinyGo ELF contract passed.")
print("Load windows: IROM 0x42000000+, DROM 0x3C000000+")
print("Required linker symbols:")
for name in required:
    print(f"  {name}")
