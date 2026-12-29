import importlib.util
import unittest
from pathlib import Path

SCRIPT = Path(__file__).parent.parent / "provision-wifi-linux.py"
SPEC = importlib.util.spec_from_file_location("provision_wifi", SCRIPT)
MODULE = importlib.util.module_from_spec(SPEC)
assert SPEC.loader is not None
SPEC.loader.exec_module(MODULE)


class CredentialRecordTests(unittest.TestCase):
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
