#!/usr/bin/env python3
import json
import tempfile
import unittest
from pathlib import Path

from prepare_target import LINKER_MARKER, LINKER_MEMORY_MARKER, TARGET_NAME, prepare_target


class PrepareTargetTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name) / "tinygo"
        (self.root / "targets").mkdir(parents=True)
        (self.root / "targets" / (TARGET_NAME + ".json")).write_text('{"inherits":["esp32s3"]}\n')
        (self.root / "targets" / "esp32s3.ld").write_text(
            "ENTRY(main)\n" + LINKER_MEMORY_MARKER + "\n"
            + LINKER_MARKER + "\n"
            "_flash_data_mmu_index = _drom_mmu_index + _drom_mmu_pages;\n"
            "_flash_data_mmu_pages = (_flash_data_phys_end + 0xFFFF) / 0x10000 - __flash_data_phys / 0x10000;\n"
        )
        self.output = Path(self.temp.name) / "out"

    def tearDown(self):
        self.temp.cleanup()

    def test_generates_target_and_replaces_exact_linker_block(self):
        target = prepare_target(self.root, self.output, 0x400000, 0x400000, 0x1000000)
        spec = json.loads(target.read_text())
        self.assertEqual(spec["inherits"], [TARGET_NAME])
        linker = Path(spec["linkerscript"]).read_text()
        self.assertIn("__flash_data_phys = 0x00400000;", linker)
        self.assertIn("_flash_data_phys_end = 0x00800000;", linker)
        self.assertIn("<= 256", linker)
        self.assertIn("LENGTH = 0x53700", linker)
        self.assertIn("0x403CB700", linker)
        self.assertIn("0x3FCDB700", linker)
        self.assertNotIn(LINKER_MARKER, linker)
        self.assertNotIn(LINKER_MEMORY_MARKER, linker)

    def test_rejects_unaligned_or_out_of_range_partitions(self):
        for values in (
            (0x401000, 0x400000, 0x1000000),
            (0x400000, 0x3FF000, 0x1000000),
            (0xC00000, 0x500000, 0x1000000),
            (0x400000, 0x400000, 0x600000),
        ):
            with self.subTest(values=values):
                with self.assertRaises(ValueError):
                    prepare_target(self.root, self.output, *values)

    def test_fails_closed_if_upstream_linker_contract_changes(self):
        path = self.root / "targets" / "esp32s3.ld"
        path.write_text("ENTRY(main)\n" + LINKER_MEMORY_MARKER.replace("416K", "400K") + "\n" + LINKER_MARKER)
        with self.assertRaises(ValueError):
            prepare_target(self.root, self.output, 0x400000, 0x400000, 0x1000000)


if __name__ == "__main__":
    unittest.main()
