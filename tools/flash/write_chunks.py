#!/usr/bin/env python3
"""Flash an ESP32 in one ROM-loader session, reconnecting only after failures.

Requires esptool 5.5.0. The ESP32 ROM flasher is used deliberately; the
project's board has a known issue starting the esptool stub flasher.
"""

from __future__ import annotations

import argparse
import hashlib
import os
import sys
import time
from contextlib import AbstractContextManager
from pathlib import Path
from typing import Callable

import esptool
from esptool.cmds import attach_flash, connect_esp, reset_chip, verify_flash, write_flash

SUPPORTED_ESPTOOL = "5.5.0"
DEFAULT_BAUD = 460800
DEFAULT_CHUNK_SIZE = 65536
DEFAULT_MAX_ATTEMPTS = 3


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for block in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def read_checkpoint(path: Path, image_hash: str, slot_offset: int, image_size: int, chunk_size: int) -> int:
    if not path.exists():
        return 0
    try:
        saved_hash, saved_slot, saved_next = path.read_text(encoding="ascii").split()
        next_offset = int(saved_next, 10)
        if (
            saved_hash == image_hash
            and int(saved_slot, 10) == slot_offset
            and 0 <= next_offset <= image_size
            and (next_offset == image_size or next_offset % chunk_size == 0)
        ):
            return next_offset
    except (OSError, ValueError):
        pass
    print("Ignoring stale or invalid flash checkpoint; starting application from the beginning")
    return 0


def write_checkpoint(path: Path, image_hash: str, slot_offset: int, next_offset: int) -> None:
    temporary = path.with_name(path.name + ".tmp")
    temporary.write_text(f"{image_hash} {slot_offset} {next_offset}\n", encoding="ascii")
    os.replace(temporary, path)


class FlashSession:
    """Own one esptool connection; reconnects are explicit and exception-safe."""

    def __init__(self, port: str, baud: int) -> None:
        self.port = port
        self.baud = baud
        self._context: AbstractContextManager | None = None
        self.esp = None

    def connect(self) -> None:
        if self.esp is not None:
            return
        context = connect_esp(port=self.port)
        try:
            esp = context.__enter__()
            esp.change_baud(self.baud)
            attach_flash(esp)
        except Exception:
            try:
                context.__exit__(*sys.exc_info())
            except Exception:
                pass
            raise
        self._context = context
        self.esp = esp

    def close(self) -> None:
        context, self._context = self._context, None
        self.esp = None
        if context is not None:
            try:
                context.__exit__(None, None, None)
            except Exception:
                pass

    def reset(self) -> None:
        if self.esp is None:
            raise RuntimeError("cannot reset: ESP32 is not connected")
        reset_chip(self.esp, "hard-reset")
        self.close()


def run_with_retry(
    session: FlashSession,
    label: str,
    operation: Callable,
    attempts: int,
) -> None:
    for attempt in range(1, attempts + 1):
        try:
            session.connect()
            operation(session.esp)
            return
        except Exception as error:
            session.close()
            if attempt == attempts:
                raise RuntimeError(f"{label} failed after {attempts} attempts") from error
            print(
                f"{label} failed ({error}); reconnecting for attempt "
                f"{attempt + 1}/{attempts}...",
                file=sys.stderr,
                flush=True,
            )
            time.sleep(2)


def flash_and_verify(esp, offset: int, image: Path) -> None:
    address_data = [(offset, str(image))]
    write_flash(esp, address_data)
    verify_flash(esp, address_data)


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", required=True)
    parser.add_argument("--baud", type=int, default=DEFAULT_BAUD)
    parser.add_argument("--bootloader-offset", type=lambda value: int(value, 0), required=True)
    parser.add_argument("--bootloader", type=Path, required=True)
    parser.add_argument("--state-offset", type=lambda value: int(value, 0), required=True)
    parser.add_argument("--state-image", type=Path, required=True)
    parser.add_argument("--app-offset", type=lambda value: int(value, 0), required=True)
    parser.add_argument("--app-image", type=Path, required=True)
    parser.add_argument("--chunk-size", type=int, default=DEFAULT_CHUNK_SIZE)
    parser.add_argument("--max-attempts", type=int, default=DEFAULT_MAX_ATTEMPTS)
    parser.add_argument("--progress-file", type=Path, required=True)
    return parser.parse_args()


def main() -> int:
    args = parse_args()
    if getattr(esptool, "__version__", None) != SUPPORTED_ESPTOOL:
        print(
            f"esptool {SUPPORTED_ESPTOOL} is required (found "
            f"{getattr(esptool, '__version__', 'unknown')}); install it with "
            f"'python3 -m pip install esptool=={SUPPORTED_ESPTOOL}'",
            file=sys.stderr,
        )
        return 2
    if args.baud < 115200 or args.chunk_size <= 0 or args.chunk_size % 4096:
        print("baud must be >=115200 and chunk size must be a positive 4 KiB multiple", file=sys.stderr)
        return 2
    if args.max_attempts < 1:
        print("max attempts must be at least 1", file=sys.stderr)
        return 2
    for image in (args.bootloader, args.state_image, args.app_image):
        if not image.is_file():
            print(f"flash image not found: {image}", file=sys.stderr)
            return 2

    app_size = args.app_image.stat().st_size
    if app_size <= 0:
        print("application image is empty", file=sys.stderr)
        return 2

    image_hash = sha256_file(args.app_image)
    next_offset = read_checkpoint(
        args.progress_file, image_hash, args.app_offset, app_size, args.chunk_size
    )
    if next_offset:
        print(f"Resuming application flash at {next_offset} / {app_size} bytes")

    session = FlashSession(args.port, args.baud)
    try:
        # Initialize the bootloader and redundant boot-state sectors in the
        # same serial session used for the application chunks.
        run_with_retry(
            session,
            "Bootloader and boot-state write",
            lambda esp: (
                flash_and_verify(esp, args.bootloader_offset, args.bootloader),
                flash_and_verify(esp, args.state_offset, args.state_image),
            ),
            args.max_attempts,
        )

        while next_offset < app_size:
            chunk_index = next_offset // args.chunk_size
            chunk_path = args.progress_file.parent / "flash-chunk.bin"
            with args.app_image.open("rb") as source, chunk_path.open("wb") as target:
                source.seek(next_offset)
                remaining = min(args.chunk_size, app_size - next_offset)
                target.write(source.read(remaining))
            chunk_size = chunk_path.stat().st_size
            if chunk_size == 0:
                raise RuntimeError("internal error: generated an empty application chunk")
            chunk_offset = args.app_offset + next_offset
            print(
                f"Flashing app chunk: image bytes {next_offset}-"
                f"{next_offset + chunk_size - 1} of {app_size} "
                f"at 0x{chunk_offset:x}",
                flush=True,
            )
            run_with_retry(
                session,
                f"Application chunk {chunk_index}",
                lambda esp, offset=chunk_offset, path=chunk_path: flash_and_verify(
                    esp, offset, path
                ),
                args.max_attempts,
            )
            next_offset += chunk_size
            write_checkpoint(args.progress_file, image_hash, args.app_offset, next_offset)

        session.reset()
    finally:
        session.close()

    args.progress_file.unlink(missing_ok=True)
    (args.progress_file.parent / "flash-chunk.bin").unlink(missing_ok=True)
    print("Application written and verified in sector-aligned chunks.")
    print("Done. Serial log: tinygo monitor -port=" + args.port)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
