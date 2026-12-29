import csv
import importlib.util
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).parent.parent / "provision-wifi-linux.py"
SPEC = importlib.util.spec_from_file_location("provision_wifi", SCRIPT)
MODULE = importlib.util.module_from_spec(SPEC)
assert SPEC.loader is not None
SPEC.loader.exec_module(MODULE)


class CredentialRecordTests(unittest.TestCase):
    def test_nvs_csv_has_three_real_rows_and_correct_namespace_key(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            csv_path = root / "nvs.csv"
            record_path = root / "wifi-record.bin"
            record_path.write_bytes(MODULE.encode_record("Home", "12345678"))

            MODULE.write_nvs_csv(csv_path, record_path)

            with csv_path.open(encoding="utf-8", newline="") as csv_file:
                rows = list(csv.reader(csv_file))
            self.assertEqual(
                rows,
                [
                    ["key", "type", "encoding", "value"],
                    ["product", "namespace", "", ""],
                    ["wifi_v1", "file", "binary", str(record_path)],
                ],
            )
    def test_open_network(self):
        self.assertEqual(
            MODULE.encode_record("MoonLamp", ""),
            b"MLWC" + bytes((1, 8, 0)) + b"MoonLamp",
        )

    def test_password_record(self):
        self.assertEqual(
            MODULE.encode_record("Home", "12345678"),
            b"MLWC" + bytes((1, 4, 8)) + b"Home12345678",
        )

    def test_maximum_ssid(self):
        record = MODULE.encode_record("s" * 32, "12345678")
        self.assertEqual(record[5], 32)

    def test_reject_invalid_lengths_and_psk(self):
        for ssid, password in (("", ""), ("s" * 33, ""), ("home", "short"), ("home", "p" * 65)):
            with self.subTest(ssid=len(ssid), password=len(password)):
                with self.assertRaises(ValueError):
                    MODULE.encode_record(ssid, password)

    def test_accept_64_digit_hex_psk(self):
        self.assertEqual(len(MODULE.encode_record("home", "a" * 64)), 5 + 2 + 4 + 64)


if __name__ == "__main__":
    unittest.main()
