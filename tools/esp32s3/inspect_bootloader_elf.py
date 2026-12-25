#!/usr/bin/env python3
"""Fail-closed audit of the linked ESP32-S3 second-stage bootloader ELF."""

from __future__ import annotations

import argparse
import pathlib
import struct
import sys

ELF_HEADER = struct.Struct("<16sHHIIIIIHHHHHH")
PROGRAM_HEADER = struct.Struct("<IIIIIIII")
PT_LOAD = 1
PF_X = 1
PF_W = 2

# Keep these synchronized with the ESP-IDF v5.5 S3 bootloader memory contract.
REGIONS = (
    ("entry IRAM", 0x403C8700, 0x403CB700),
    ("loader IRAM", 0x403CB700, 0x403D2700),
    ("bootloader DRAM", 0x3FCE2700, 0x3FCE7700),
)


def inspect_bytes(data: bytes) -> list[dict[str, int | str]]:
    if len(data) < ELF_HEADER.size:
        raise ValueError("ELF is shorter than its header")
    fields = ELF_HEADER.unpack_from(data)
    ident, elf_type, machine, version, entry, phoff, _, _, ehsize, phentsize, phnum, *_ = fields
    if ident[:4] != b"\x7fELF" or ident[4] != 1 or ident[5] != 1:
        raise ValueError("bootloader must be ELF32 little-endian")
    if elf_type != 2 or machine != 0x5E or version != 1:
        raise ValueError("bootloader must be a linked Xtensa executable ELF")
    if ehsize != ELF_HEADER.size or phentsize != PROGRAM_HEADER.size or phnum == 0:
        raise ValueError("unsupported or missing ELF program-header table")
    if phoff > len(data) or phnum > (len(data) - phoff) // phentsize:
        raise ValueError("truncated ELF program-header table")

    loads: list[dict[str, int | str]] = []
    for index in range(phnum):
        p_type, p_offset, p_vaddr, p_paddr, p_filesz, p_memsz, p_flags, p_align = (
            PROGRAM_HEADER.unpack_from(data, phoff + index * phentsize)
        )
        if p_type != PT_LOAD:
            continue
        if p_filesz > p_memsz:
            raise ValueError(f"PT_LOAD {index}: file size exceeds memory size")
        if p_offset > len(data) or p_filesz > len(data) - p_offset:
            raise ValueError(f"PT_LOAD {index}: file contents extend past EOF")
        if p_memsz == 0:
            continue
        if p_vaddr > 0xFFFFFFFF - p_memsz:
            raise ValueError(f"PT_LOAD {index}: virtual address range overflows")
        end = p_vaddr + p_memsz
        region = next((name for name, low, high in REGIONS if p_vaddr >= low and end <= high), None)
        if region is None:
            raise ValueError(
                f"PT_LOAD {index}: [{p_vaddr:#010x}, {end:#010x}) is outside bootloader RAM"
            )
        if p_align not in (0, 1) and (p_align & (p_align - 1)):
            raise ValueError(f"PT_LOAD {index}: alignment is not a power of two")
        if p_align > 1 and (p_vaddr - p_offset) % p_align:
            raise ValueError(f"PT_LOAD {index}: virtual address/file offset are incongruent")
        loads.append({
            "index": index,
            "start": p_vaddr,
            "end": end,
            "filesz": p_filesz,
            "memsz": p_memsz,
            "flags": p_flags,
            "region": region,
        })

    if not loads:
        raise ValueError("ELF has no loadable segments")
    ordered = sorted(loads, key=lambda item: int(item["start"]))
    for previous, current in zip(ordered, ordered[1:]):
        if int(current["start"]) < int(previous["end"]):
            raise ValueError("PT_LOAD memory ranges overlap")

    entry_region = next((name for name, low, high in REGIONS if low <= entry < high), None)
    if entry_region != "entry IRAM":
        raise ValueError(f"ELF entry {entry:#010x} is not in the reclaimable entry IRAM window")
    if not any(
        item["region"] == "entry IRAM"
        and int(item["start"]) <= entry < int(item["end"])
        and int(item["flags"]) & PF_X
        for item in loads
    ):
        raise ValueError("ELF entry is not covered by an executable PT_LOAD segment")

    present = {str(item["region"]) for item in loads}
    missing = {"entry IRAM", "loader IRAM", "bootloader DRAM"} - present
    if missing:
        raise ValueError("ELF is missing required load regions: " + ", ".join(sorted(missing)))
    return loads


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("elf", type=pathlib.Path)
    args = parser.parse_args()
    try:
        data = args.elf.read_bytes()
        loads = inspect_bytes(data)
    except (OSError, ValueError) as exc:
        print(f"S3 bootloader ELF audit failed: {exc}", file=sys.stderr)
        return 1

    for item in loads:
        print(
            f"PT_LOAD {item['index']}: {item['region']} "
            f"[{int(item['start']):#010x}, {int(item['end']):#010x}) "
            f"file={item['filesz']} memory={item['memsz']} flags={int(item['flags']):#x}"
        )
    print(f"S3 bootloader ELF memory map verified ({len(loads)} load segments).")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
