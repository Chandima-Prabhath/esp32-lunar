#!/usr/bin/env python3
import struct
import unittest

from inspect_bootloader_elf import inspect_bytes

HEADER = struct.Struct("<16sHHIIIIIHHHHHH")
PHDR = struct.Struct("<IIIIIIII")


def make_elf(*, entry=0x403C8700, segments=None, little_endian=True):
    if segments is None:
        segments = [
            (0x403C8700, 0x20, 0x20, 5),
            (0x403CB700, 0x40, 0x40, 5),
            (0x3FCE2700, 0x20, 0x40, 6),
        ]
    phoff = HEADER.size
    data_offset = phoff + len(segments) * PHDR.size
    ident = b"\x7fELF" + bytes((1, 1 if little_endian else 2, 1)) + bytes(9)
    header = HEADER.pack(
        ident, 2, 0x5E, 1, entry, phoff, 0, 0,
        HEADER.size, PHDR.size, len(segments), 0, 0, 0,
    )
    payload = bytearray(header)
    file_offset = data_offset
    for address, file_size, memory_size, flags in segments:
        payload.extend(PHDR.pack(1, file_offset, address, address, file_size,
                                 memory_size, flags, 4))
        file_offset += file_size
    for _, file_size, _, _ in segments:
        payload.extend(bytes(file_size))
    return bytes(payload)


class BootloaderELFTests(unittest.TestCase):
    def test_accepts_expected_memory_map(self):
        loads = inspect_bytes(make_elf())
        self.assertEqual({item["region"] for item in loads},
                         {"entry IRAM", "loader IRAM", "bootloader DRAM"})

    def test_rejects_wrong_endianness(self):
        with self.assertRaisesRegex(ValueError, "ELF32 little-endian"):
            inspect_bytes(make_elf(little_endian=False))

    def test_rejects_entry_outside_entry_window(self):
        with self.assertRaisesRegex(ValueError, "entry"):
            inspect_bytes(make_elf(entry=0x403CB700))

    def test_rejects_segment_outside_reserved_ram(self):
        segments = [
            (0x403C8700, 0x20, 0x20, 5),
            (0x403CB700, 0x40, 0x40, 5),
            (0x3FCE2700, 0x20, 0x40, 6),
            (0x3FC88000, 0x10, 0x10, 6),
        ]
        with self.assertRaisesRegex(ValueError, "outside bootloader RAM"):
            inspect_bytes(make_elf(segments=segments))

    def test_rejects_overlapping_segments(self):
        segments = [
            (0x403C8700, 0x20, 0x20, 5),
            (0x403CB700, 0x40, 0x40, 5),
            (0x403CB720, 0x20, 0x20, 5),
            (0x3FCE2700, 0x20, 0x40, 6),
        ]
        with self.assertRaisesRegex(ValueError, "overlap"):
            inspect_bytes(make_elf(segments=segments))

    def test_rejects_truncated_program_header_table(self):
        data = make_elf()[:HEADER.size + PHDR.size]
        with self.assertRaisesRegex(ValueError, "truncated"):
            inspect_bytes(data)


if __name__ == "__main__":
    unittest.main()
