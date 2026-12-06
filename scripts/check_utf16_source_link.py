#!/usr/bin/env python3
"""Verify the Aeneas input is the exact production helper through a Git symlink."""

from __future__ import annotations

import os
import sys
from pathlib import Path


EXPECTED_LINKS = {
    "utf16_offset.rs": (
        "../../../crates/teloxide-core/src/types/utf16_offset.rs",
        "crates/teloxide-core/src/types",
    ),
    "wire_policy.rs": (
        "../../../crates/teloxide-core/src/types/wire_policy.rs",
        "crates/teloxide-core/src/types",
    ),
    "message_policy.rs": (
        "../../../crates/teloxide-core/src/types/message_policy.rs",
        "crates/teloxide-core/src/types",
    ),
    "update_policy.rs": (
        "../../../crates/teloxide-core/src/types/update_policy.rs",
        "crates/teloxide-core/src/types",
    ),
    "get_or_default.rs": (
        "../../../crates/teloxide/src/dispatching/dialogue/get_or_default.rs",
        "crates/teloxide/src/dispatching/dialogue",
    ),
}


def fail(message: str) -> None:
    raise SystemExit(f"UTF-16 production-source link: {message}")


def main() -> None:
    if len(sys.argv) != 2:
        fail("usage: check_utf16_source_link.py <repository-root>")

    root = Path(sys.argv[1]).resolve()
    for name, (expected_link, production_dir) in EXPECTED_LINKS.items():
        source_link = root / "verification/utf16/src" / name
        production = root / production_dir / name

        if not source_link.is_symlink():
            fail(f"{source_link} is not a symlink")
        target = os.readlink(source_link)
        if target != expected_link:
            fail(f"expected link target {expected_link!r}, found {target!r}")
        try:
            resolved_link = source_link.resolve(strict=True)
            resolved_production = production.resolve(strict=True)
        except OSError as error:
            fail(f"cannot resolve production source: {error}")
        if resolved_link != resolved_production:
            fail(f"{source_link} resolves to {resolved_link}, not {resolved_production}")

        print(f"PASS: {source_link.relative_to(root)} is the exact production-source symlink")


if __name__ == "__main__":
    main()
