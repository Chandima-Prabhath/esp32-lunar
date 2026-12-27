#!/usr/bin/env python3
"""Generate a local Ed25519 OTA key and update the Rust firmware trust anchor.

Requires Python 3 and OpenSSL. The private seed is never printed or committed.
Run from firmware/rust: python3 tools/generate-ota-key.py
"""
from __future__ import annotations

import os
import re
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SEED_PATH = ROOT / ".ota-development-signing-seed.hex"
CRYPTO_PATH = ROOT / "crates/lunar-core/src/crypto.rs"
# RFC 8410 DER prefixes for Ed25519 PKCS#8 private keys and SPKI public keys.
PKCS8_PREFIX = bytes.fromhex("302e020100300506032b657004220420")
SPKI_PREFIX = bytes.fromhex("302a300506032b6570032100")


def main() -> None:
    if os.name != "posix":
        raise SystemExit("This tool currently supports Linux and macOS (POSIX permissions).")
    if SEED_PATH.exists():
        raise SystemExit(f"Refusing to overwrite existing private key: {SEED_PATH}")

    try:
        result = subprocess.run(
            ["openssl", "rand", "-hex", "32"],
            check=True, capture_output=True, text=True,
        )
    except FileNotFoundError:
        raise SystemExit("OpenSSL is required. Install OpenSSL and ensure 'openssl' is on PATH.")
    except subprocess.CalledProcessError as exc:
        raise SystemExit(f"OpenSSL random generation failed: {exc.stderr.strip()}")

    seed_hex = result.stdout.strip()
    if not re.fullmatch(r"[0-9a-fA-F]{64}", seed_hex):
        raise SystemExit("OpenSSL returned an invalid 32-byte seed.")
    seed = bytes.fromhex(seed_hex)

    with tempfile.TemporaryDirectory(prefix="lunar-ota-key-") as temp:
        private_der = Path(temp) / "private.der"
        private_der.write_bytes(PKCS8_PREFIX + seed)
        private_der.chmod(0o600)
        try:
            public_result = subprocess.run(
                ["openssl", "pkey", "-inform", "DER", "-in", str(private_der),
                 "-pubout", "-outform", "DER"],
                check=True, capture_output=True,
            )
        except subprocess.CalledProcessError as exc:
            detail = exc.stderr.decode(errors="replace").strip()
            raise SystemExit(f"OpenSSL could not derive the Ed25519 public key: {detail}")
        public_der = public_result.stdout
        if len(public_der) != len(SPKI_PREFIX) + 32 or not public_der.startswith(SPKI_PREFIX):
            raise SystemExit("OpenSSL returned an unexpected Ed25519 public-key encoding.")
        public_key = public_der[len(SPKI_PREFIX):]

    source = CRYPTO_PATH.read_text()
    pattern = re.compile(
        r"(pub const RELEASE_PUBLIC_KEY: \\[u8; 32\\] = \\[).*?(\\];)",
        re.DOTALL,
    )
    replacement = r"\1" + "\n" + ",\n".join(
        "    " + ", ".join(f"0x{byte:02x}" for byte in public_key[i:i + 4])
        for i in range(0, 32, 4)
    ) + "\n" + r"\2"
    updated, count = pattern.subn(replacement, source)
    if count != 1:
        raise SystemExit("Could not uniquely locate RELEASE_PUBLIC_KEY; no files changed.")

    # O_EXCL prevents overwriting a key created concurrently; mode 0600 limits access.
    try:
        fd = os.open(SEED_PATH, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    except FileExistsError:
        raise SystemExit(f"Refusing to overwrite existing private key: {SEED_PATH}")
    try:
        with os.fdopen(fd, "w", encoding="ascii") as secret:
            secret.write(seed.hex())
            secret.flush()
            os.fsync(secret.fileno())
        temp_source = CRYPTO_PATH.with_suffix(".rs.new")
        temp_source.write_text(updated)
        os.chmod(temp_source, CRYPTO_PATH.stat().st_mode & 0o777)
        os.replace(temp_source, CRYPTO_PATH)
    except Exception:
        SEED_PATH.unlink(missing_ok=True)
        raise

    print("Generated a fresh development Ed25519 keypair.")
    print(f"Updated public trust anchor: {CRYPTO_PATH.relative_to(ROOT)}")
    print(f"Saved private seed (64 hex characters, no newline): {SEED_PATH}")
    print("The private seed was not displayed.")
    print("Next, from firmware/rust, set the GitHub Actions secret with:")
    print("  gh secret set LUNAR_OTA_DEVELOPMENT_SIGNING_KEY_HEX < .ota-development-signing-seed.hex")
    print("Commit the public-key change, rebuild and USB-flash that firmware before publishing OTA.")


if __name__ == "__main__":
    main()
