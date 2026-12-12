#!/usr/bin/env python3
"""Verify the storage harness compiles the exact production `v2` module."""

from __future__ import annotations

import os
import sys
from pathlib import Path

EXPECTED_LINK = "../../../crates/teloxide-storage/src/v2.rs"
PRODUCTION_PATH = "crates/teloxide-storage/src/v2.rs"


def fail(message: str) -> None:
    raise SystemExit(f"storage production-source link: {message}")


def main() -> None:
    if len(sys.argv) != 2:
        fail("usage: check_storage_source_link.py <repository-root>")

    root = Path(sys.argv[1]).resolve()
    source_link = root / "verification/storage/src/v2.rs"
    production = root / PRODUCTION_PATH

    if not source_link.is_symlink():
        fail(f"{source_link} is not a symlink")
    target = os.readlink(source_link)
    if target != EXPECTED_LINK:
        fail(f"expected link target {EXPECTED_LINK!r}, found {target!r}")
    if production.is_symlink() or not production.is_file():
        fail(f"canonical production path {production} is not a regular file")
    try:
        resolved_link = source_link.resolve(strict=True)
    except OSError as error:
        fail(f"cannot resolve production source: {error}")
    if resolved_link != production:
        fail(f"{source_link} resolves to {resolved_link}, not canonical path {production}")

    print(f"PASS: {source_link.relative_to(root)} is the exact production-source symlink")


if __name__ == "__main__":
    main()
