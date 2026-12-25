#!/usr/bin/env python3
"""Validate the pinned TinyGo ESP32-S3 ELF and binary layout contract."""
import math
import re
import struct
import subprocess
import argparse
import sys
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("elf")
parser.add_argument("binary")
parser.add_argument("--flash-data-offset", required=True, type=lambda value: int(value, 0))
parser.add_argument("--flash-data-size", required=True, type=lambda value: int(value, 0))
parser.add_argument(
    "--allow-unused-flash-data-symbols", action="store_true",
    help="allow omitted PROVIDE virtual bounds when the application does not reference machine.Flash",
)
args = parser.parse_args()
elf_path, bin_path = Path(args.elf), Path(args.binary)
elf_bytes = elf_path.read_bytes()
bin_bytes = bin_path.read_bytes()

def readelf(*args):
    return subprocess.run(
        ["readelf", *args, str(elf_path)],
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

# ESP-IDF v5.5's ESP32-S3 second-stage bootloader reserves:
#   IRAM loader text: 0x403CB700..0x403D2700
#   DRAM data:        0x3FCE2700..0x3FCE7700
# The entry stub at 0x403C8700..0x403CB700 is reclaimable after control
# enters boot_main in the loader-text region. App static segments stay below
# the active loader-text and DRAM boundaries; runtime heap reuse is post-jump.
LOAD_RE = re.compile(
    r"^\s*LOAD\s+0x[0-9a-fA-F]+\s+0x([0-9a-fA-F]+)\s+"
    r"0x[0-9a-fA-F]+\s+0x[0-9a-fA-F]+\s+0x([0-9a-fA-F]+)\s+",
    re.MULTILINE,
)
load_segments = []
for match in LOAD_RE.finditer(program_headers):
    address, memory_size = (int(value, 16) for value in match.groups())
    if memory_size == 0:
        continue
    end = address + memory_size
    allowed = (
        (0x3FC88000, 0x3FCDB700, "application DRAM"),
        (0x40378000, 0x403CB700, "application IRAM"),
        (0x42000000, 0x43000000, "S3 IROM"),
        (0x3C000000, 0x3D000000, "S3 DROM"),
    )
    if not any(low <= address and end <= high for low, high, _ in allowed):
        raise SystemExit(
            f"ELF PT_LOAD segment 0x{address:08x}..0x{end:08x} "
            "overlaps reserved bootloader memory or uses an unsupported memory region"
        )
    load_segments.append((address, end))
if not load_segments:
    raise SystemExit("fixture ELF contains no loadable memory segments")

# Parse ELF32 section headers to compare the actual ESP image payload with
# the ELF and inspect the startup literal pool without third-party packages.
if elf_bytes[:4] != b"\x7fELF" or elf_bytes[4] != 1 or elf_bytes[5] != 1:
    raise SystemExit("expected a little-endian ELF32 fixture")
e_shoff = struct.unpack_from("<I", elf_bytes, 32)[0]
e_shentsize, e_shnum, e_shstrndx = struct.unpack_from("<HHH", elf_bytes, 46)
if e_shentsize != 40 or e_shnum == 0 or e_shstrndx >= e_shnum:
    raise SystemExit("unexpected ELF section-header format")
sections = []
for index in range(e_shnum):
    entry = struct.unpack_from("<IIIIIIIIII", elf_bytes, e_shoff + index * e_shentsize)
    sections.append({"name_offset": entry[0], "type": entry[1], "flags": entry[2],
                     "addr": entry[3], "offset": entry[4], "size": entry[5]})
shstr = sections[e_shstrndx]
shstr_bytes = elf_bytes[shstr["offset"]:shstr["offset"] + shstr["size"]]
for section in sections:
    start = section["name_offset"]
    end = shstr_bytes.find(b"\0", start)
    section["name"] = shstr_bytes[start:end].decode("ascii")
by_name = {section["name"]: section for section in sections}

def section_bytes(name):
    section = by_name.get(name)
    if section is None or section["type"] != 1 or not (section["flags"] & 2):
        raise SystemExit(f"missing allocatable PROGBITS section {name}")
    return elf_bytes[section["offset"]:section["offset"] + section["size"]]

symbols_output = readelf("-sW")
symbols = {}
for line in symbols_output.splitlines():
    match = re.match(r"\s*\d+:\s+([0-9a-fA-F]+)\s+\d+\s+\S+\s+(\S+)\s+\S+\s+(\S+)\s+(\S+)", line)
    if not match:
        continue
    value, binding, section_index, name = match.groups()
    if binding not in ("GLOBAL", "WEAK"):
        continue
    parsed = {"value": int(value, 16), "section": section_index}
    if name in symbols and symbols[name] != parsed:
        raise SystemExit(f"conflicting linker symbol definitions for {name}")
    symbols[name] = parsed

required = (
    "_irom_flash_addr", "_drom_flash_addr", "_irom_mmu_pages",
    "_drom_mmu_index", "_drom_mmu_pages", "__flash_data_phys",
    "_flash_data_mmu_index", "_flash_data_mmu_pages", "_ram_image_size",
    "_irom_start", "_irom_end", "_drom_start", "_drom_end",
    "_drom_flash_offset", "_drom_flash_start", "_drom_flash_end",
    "_flash_data_phys_end",
)
for name in required:
    if name not in symbols:
        raise SystemExit(f"missing required linker symbol {name}")
v = {name: item["value"] for name, item in symbols.items()}

data_section = by_name[".data"]
iram_bytes = section_bytes(".iram")
for name in ("_irom_flash_addr", "_drom_flash_addr"):
    addr = v[name]
    if not (data_section["addr"] <= addr and addr + 4 <= data_section["addr"] + data_section["size"]):
        raise SystemExit(f"{name} does not point into the ROM-loaded .data segment")

page = 0x10000
if v["_irom_mmu_pages"] != math.ceil((v["_irom_end"] - 0x42000000) / page):
    raise SystemExit("IROM MMU page count does not match the linked IROM range")
if v["_drom_mmu_index"] != (v["_drom_start"] - 0x3C000000) // page:
    raise SystemExit("DROM MMU index does not match the linked DROM start")
if v["_drom_mmu_index"] != v["_irom_mmu_pages"]:
    raise SystemExit("IROM and DROM do not occupy contiguous shared MMU entries")
if v["_drom_mmu_pages"] != math.ceil((v["_drom_end"] - 0x3C000000) / page) - v["_drom_mmu_index"]:
    raise SystemExit("DROM MMU page count does not match the linked DROM range")
if v["_flash_data_mmu_index"] != v["_drom_mmu_index"] + v["_drom_mmu_pages"]:
    raise SystemExit("machine.Flash MMU entries do not follow DROM")
expected_drom_start = (v["_drom_flash_offset"] & ~(page - 1)) + (v["_drom_start"] & (page - 1))
if v["_drom_flash_start"] != expected_drom_start or v["_drom_flash_end"] != v["_drom_flash_start"] + (v["_drom_end"] - v["_drom_start"]):
    raise SystemExit("DROM physical offsets do not match the linked DROM payload")
expected_phys = args.flash_data_offset
expected_phys_end = expected_phys + args.flash_data_size
if expected_phys == 0 or args.flash_data_size == 0 or expected_phys % page or args.flash_data_size % page:
    raise SystemExit("profile-selected machine.Flash partition is not positive and 64 KiB aligned")
if expected_phys_end > 16 * 1024 * 1024:
    raise SystemExit("machine.Flash partition exceeds the ESP32-S3 flash MMU window")
if v["__flash_data_phys"] != expected_phys or v["_flash_data_phys_end"] != expected_phys_end:
    raise SystemExit("machine.Flash linker symbols do not match the profile-selected physical partition")
expected_flash_pages = math.ceil(expected_phys_end / page) - expected_phys // page
if v["_flash_data_mmu_pages"] != expected_flash_pages:
    raise SystemExit("machine.Flash MMU page count does not match the linker flash range")
if v["_flash_data_mmu_index"] + v["_flash_data_mmu_pages"] > 256:
    raise SystemExit("IROM/DROM/machine.Flash exceed the S3 lower 16 MiB MMU window")
virtual_flash_symbols = ("__flash_data_start", "__flash_data_end")
present_virtual_flash_symbols = [name in symbols for name in virtual_flash_symbols]
if all(present_virtual_flash_symbols):
    expected_virtual_start = 0x3C000000 + v["_flash_data_mmu_index"] * page + v["__flash_data_phys"] % page
    expected_virtual_end = expected_virtual_start + (v["_flash_data_phys_end"] - v["__flash_data_phys"])
    if v["__flash_data_start"] != expected_virtual_start or v["__flash_data_end"] != expected_virtual_end:
        raise SystemExit("machine.Flash virtual bounds do not match its physical mapping")
elif any(present_virtual_flash_symbols):
    raise SystemExit("ELF contains only one machine.Flash virtual bound symbol")
elif not args.allow_unused_flash_data_symbols:
    raise SystemExit("missing machine.Flash virtual bound symbols; pass --allow-unused-flash-data-symbols only when machine.Flash is unused")
else:
    print("machine.Flash virtual bounds omitted: application does not reference machine.Flash")

# TinyGo v0.45.0's S3 startup assembly stores these eight mapping values in
# one ordered literal block in .iram. Locate it by contents, never by a fixed
# section offset, so a changed startup layout fails closed.
literal_words = (
    v["_irom_flash_addr"], v["_irom_mmu_pages"],
    v["_drom_flash_addr"], v["_drom_mmu_index"], v["_drom_mmu_pages"],
    v["__flash_data_phys"], v["_flash_data_mmu_index"], v["_flash_data_mmu_pages"],
)
literal_bytes = struct.pack("<8I", *literal_words)
literal_offsets = [offset for offset in range(0, len(iram_bytes) - len(literal_bytes) + 1, 4)
                   if iram_bytes[offset:offset + len(literal_bytes)] == literal_bytes]
if len(literal_offsets) != 1:
    raise SystemExit(f"expected one S3 startup MMU literal block in .iram, found {len(literal_offsets)}")

ram_image_size = v["_ram_image_size"]
irom_offset = (ram_image_size & ~(page - 1)) + (v["_irom_start"] & (page - 1))
if irom_offset < ram_image_size:
    irom_offset += page
drom_min_offset = irom_offset + (v["_irom_end"] - v["_irom_start"])
drom_offset = (drom_min_offset & ~(page - 1)) + (v["_drom_start"] & (page - 1))
if drom_offset < drom_min_offset:
    drom_offset += page

# Parse the ESP image and compare its RAM payloads with the ELF. TinyGo's ESP
# image writer relocates the two flash-address words in .data after laying out
# IROM/DROM; validate those patched values against the offsets computed above
# while requiring every other .data byte and the entire .iram section to match.
if len(bin_bytes) < 24 or bin_bytes[0] != 0xE9:
    raise SystemExit("fixture binary is not an ESP image")
off = 24
segments = {}
for _ in range(bin_bytes[1]):
    if off + 8 > len(bin_bytes):
        raise SystemExit("truncated ESP image segment header")
    address, length = struct.unpack_from("<II", bin_bytes, off)
    off += 8
    if off + length > len(bin_bytes):
        raise SystemExit("truncated ESP image segment payload")
    segments[address] = bin_bytes[off:off + length]
    off += length

iram_section = by_name[".iram"]
iram_expected = section_bytes(".iram")
iram_actual = segments.get(iram_section["addr"])
if iram_actual != iram_expected:
    raise SystemExit("ESP binary RAM segment does not match ELF .iram")

data_expected = bytearray(section_bytes(".data"))
data_actual = segments.get(data_section["addr"])
if data_actual is None or len(data_actual) != len(data_expected):
    actual_size = "missing" if data_actual is None else str(len(data_actual))
    raise SystemExit(
        f"ESP binary .data segment size mismatch: ELF size={len(data_expected)}, image size={actual_size}"
    )
for symbol_name, expected_flash_page_base in (
    ("_irom_flash_addr", irom_offset & ~(page - 1)),
    ("_drom_flash_addr", drom_offset & ~(page - 1)),
):
    word_offset = v[symbol_name] - data_section["addr"]
    if word_offset < 0 or word_offset + 4 > len(data_actual):
        raise SystemExit(f"{symbol_name} is outside the binary .data segment")
    actual_flash_offset = struct.unpack_from("<I", data_actual, word_offset)[0]
    if actual_flash_offset != expected_flash_page_base:
        raise SystemExit(
            f"{symbol_name} MMU page-base mismatch: expected flash+0x{expected_flash_page_base:x}, "
            f"image contains flash+0x{actual_flash_offset:x}"
        )
    data_expected[word_offset:word_offset + 4] = data_actual[word_offset:word_offset + 4]
if data_actual != data_expected:
    mismatch = next(
        index for index, (left, right) in enumerate(zip(data_expected, data_actual)) if left != right
    )
    raise SystemExit(
        f"ESP binary .data differs from ELF outside TinyGo flash relocations at offset 0x{mismatch:x}"
    )
for name, offset, start_symbol, end_symbol in (
    (".text", irom_offset, "_irom_start", "_irom_end"),
    (".rodata", drom_offset, "_drom_start", "_drom_end"),
):
    section = by_name[name]
    expected = section_bytes(name)
    if bin_bytes[offset:offset + len(expected)] != expected:
        raise SystemExit(f"ESP binary flash payload for {name} does not match ELF")
    if len(expected) != v[end_symbol] - v[start_symbol]:
        raise SystemExit(f"{name} size does not match linker boundaries")

print("ESP32-S3 TinyGo ELF/binary contract passed.")
print(f"  RAM image:       0x{ram_image_size:x} bytes")
print(f"  IROM payload:    flash+0x{irom_offset:x}, {v['_irom_mmu_pages']} MMU page(s)")
print(f"  DROM payload:    flash+0x{drom_offset:x}, index {v['_drom_mmu_index']}, {v['_drom_mmu_pages']} page(s)")
print(f"  machine.Flash:   physical 0x{v['__flash_data_phys']:x}-0x{v['_flash_data_phys_end']:x}, index {v['_flash_data_mmu_index']}, {v['_flash_data_mmu_pages']} page(s)")
print(f"  MMU literals:    .iram+0x{literal_offsets[0]:x}")
