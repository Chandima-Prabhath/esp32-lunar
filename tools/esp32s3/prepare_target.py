#!/usr/bin/env python3
"""Generate an ESP32-S3 TinyGo target with an explicit writable flash partition."""
import argparse
import json
import subprocess
from pathlib import Path

TARGET_NAME = "esp32s3-n16r8-devkit"
PAGE_SIZE = 64 * 1024
FLASH_XIP_WINDOW = 16 * 1024 * 1024
LINKER_MARKER = (
    "__flash_data_phys = ALIGN(_drom_flash_end, 4096);\n"
    "_flash_data_phys_end = MAX(__flash_data_phys, 4M);"
)


def parse_int(value):
    return int(value, 0)


def validate_partition(offset, size, capacity):
    if offset <= 0 or size <= 0:
        raise ValueError("flash data offset and size must be positive")
    if offset % PAGE_SIZE or size % PAGE_SIZE:
        raise ValueError("flash data offset and size must be aligned to 64 KiB")
    end = offset + size
    if end > capacity:
        raise ValueError("flash data partition exceeds physical flash capacity")
    if end > FLASH_XIP_WINDOW:
        raise ValueError("flash data partition exceeds the ESP32-S3 16 MiB flash XIP/MMU window")


def prepare_target(tinygo_root, output_dir, data_offset, data_size, flash_capacity):
    validate_partition(data_offset, data_size, flash_capacity)
    tinygo_root = Path(tinygo_root).resolve()
    targets_dir = tinygo_root / "targets"
    base_target = targets_dir / (TARGET_NAME + ".json")
    base_linker = targets_dir / "esp32s3.ld"
    if not base_target.is_file() or not base_linker.is_file():
        raise ValueError("TinyGo root does not contain the ESP32-S3 target/linker files")
    try:
        json.loads(base_target.read_text())
    except (OSError, json.JSONDecodeError) as exc:
        raise ValueError(f"invalid TinyGo base target JSON: {exc}") from exc

    linker = base_linker.read_text()
    if linker.count(LINKER_MARKER) != 1:
        raise ValueError("TinyGo ESP32-S3 linker flash-data block changed; refusing an unreviewed override")
    data_end = data_offset + data_size
    replacement = (
        f"__flash_data_phys = 0x{data_offset:08X};\n"
        f"_flash_data_phys_end = 0x{data_end:08X};"
    )
    linker = linker.replace(LINKER_MARKER, replacement, 1)
    linker += (
        "\n\n/* Moon Lamp profile-selected persistent flash partition assertions. */\n"
        f'ASSERT(__flash_data_phys == 0x{data_offset:08X}, "flash data base mismatch");\n'
        f'ASSERT(_flash_data_phys_end == 0x{data_end:08X}, "flash data end mismatch");\n'
        f'ASSERT(_flash_data_phys_end <= 0x{min(flash_capacity, FLASH_XIP_WINDOW):08X}, "flash data exceeds usable flash window");\n'
        'ASSERT(_flash_data_mmu_index + _flash_data_mmu_pages <= 256, "flash data exceeds S3 flash MMU entries");\n'
    )

    output_dir = Path(output_dir).resolve()
    output_dir.mkdir(parents=True, exist_ok=True)
    linker_path = output_dir / "esp32s3-lunar.ld"
    linker_path.write_text(linker)
    target_path = output_dir / "target.json"
    target_path.write_text(json.dumps({
        "inherits": [TARGET_NAME],
        "linkerscript": str(linker_path),
    }, indent=2) + "\n")
    return target_path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tinygo-root")
    parser.add_argument("--flash-data-offset", required=True, type=parse_int)
    parser.add_argument("--flash-data-size", required=True, type=parse_int)
    parser.add_argument("--flash-capacity", required=True, type=parse_int)
    parser.add_argument("--output-dir", required=True)
    args = parser.parse_args()

    root = args.tinygo_root
    if not root:
        root = subprocess.check_output(["tinygo", "env", "TINYGOROOT"], text=True).strip()
    target = prepare_target(
        root, args.output_dir, args.flash_data_offset,
        args.flash_data_size, args.flash_capacity,
    )
    print(target)


if __name__ == "__main__":
    main()
