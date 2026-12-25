import tempfile
import unittest
from pathlib import Path
from unittest import mock

import write_chunks


class CheckpointTests(unittest.TestCase):
    def test_checkpoint_is_bound_to_image_and_slot(self):
        with tempfile.TemporaryDirectory() as directory:
            checkpoint = Path(directory) / "progress.txt"
            write_chunks.write_checkpoint(checkpoint, "abc123", 0x11000, 65536)
            self.assertEqual(
                write_chunks.read_checkpoint(checkpoint, "abc123", 0x11000, 131072, 65536),
                65536,
            )
            self.assertEqual(
                write_chunks.read_checkpoint(checkpoint, "different", 0x11000, 131072, 65536),
                0,
            )
            self.assertEqual(
                write_chunks.read_checkpoint(checkpoint, "abc123", 0x21000, 131072, 65536),
                0,
            )

    def test_checkpoint_rejects_unaligned_or_out_of_range_offsets(self):
        with tempfile.TemporaryDirectory() as directory:
            checkpoint = Path(directory) / "progress.txt"
            checkpoint.write_text("abc123 69632 123\n", encoding="ascii")
            self.assertEqual(
                write_chunks.read_checkpoint(checkpoint, "abc123", 69632, 131072, 65536),
                0,
            )
            checkpoint.write_text("abc123 69632 196608\n", encoding="ascii")
            self.assertEqual(
                write_chunks.read_checkpoint(checkpoint, "abc123", 69632, 131072, 65536),
                0,
            )

    def test_checkpoint_replacement_is_atomic_and_parseable(self):
        with tempfile.TemporaryDirectory() as directory:
            checkpoint = Path(directory) / "progress.txt"
            write_chunks.write_checkpoint(checkpoint, "deadbeef", 0x11000, 65536)
            self.assertEqual(checkpoint.read_text(encoding="ascii"), "deadbeef 69632 65536\n")
            self.assertFalse(checkpoint.with_name("progress.txt.tmp").exists())


class RetryTests(unittest.TestCase):
    class FakeSession:
        def __init__(self):
            self.connected = False
            self.connect_count = 0
            self.close_count = 0
            self.esp = object()

        def connect(self):
            if not self.connected:
                self.connect_count += 1
                self.connected = True

        def close(self):
            self.close_count += 1
            self.connected = False

    def test_successful_operation_reuses_existing_session(self):
        session = self.FakeSession()
        operation = mock.Mock()
        write_chunks.run_with_retry(session, "chunk", operation, 3)
        write_chunks.run_with_retry(session, "next chunk", operation, 3)
        self.assertEqual(session.connect_count, 1)
        self.assertEqual(operation.call_count, 2)
        self.assertEqual(session.close_count, 0)

    def test_failed_operation_closes_session_before_retry(self):
        session = self.FakeSession()
        calls = []

        def flaky_operation(_esp):
            calls.append(session.connected)
            if len(calls) == 1:
                raise OSError("simulated serial disconnect")

        with mock.patch.object(write_chunks.time, "sleep"):
            write_chunks.run_with_retry(session, "chunk", flaky_operation, 2)
        self.assertEqual(calls, [True, True])
        self.assertEqual(session.connect_count, 2)
        self.assertEqual(session.close_count, 1)

    def test_flash_operation_writes_then_verifies(self):
        events = []
        with tempfile.TemporaryDirectory() as directory:
            image = Path(directory) / "chunk.bin"
            image.write_bytes(b"firmware")
            with (
                mock.patch.object(write_chunks, "write_flash", side_effect=lambda *_: events.append("write")),
                mock.patch.object(write_chunks, "verify_flash", side_effect=lambda *_: events.append("verify")),
            ):
                write_chunks.flash_and_verify(object(), 0x11000, image)
        self.assertEqual(events, ["write", "verify"])


if __name__ == "__main__":
    unittest.main()
