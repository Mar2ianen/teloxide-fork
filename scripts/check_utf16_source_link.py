#!/usr/bin/env python3
"""Verify the Aeneas input is the exact production helper through a Git symlink."""

from __future__ import annotations

import os
import sys
from pathlib import Path


EXPECTED_LINKS = {
    "utf16_offset.rs": (
        "../../../crates/teloxide-core/src/types/utf16_offset.rs",
        "crates/teloxide-core/src/types/utf16_offset.rs",
    ),
    "wire_policy.rs": (
        "../../../crates/teloxide-core/src/types/wire_policy.rs",
        "crates/teloxide-core/src/types/wire_policy.rs",
    ),
    "message_policy.rs": (
        "../../../crates/teloxide-core/src/types/message_policy.rs",
        "crates/teloxide-core/src/types/message_policy.rs",
    ),
    "update_policy.rs": (
        "../../../crates/teloxide-core/src/types/update_policy.rs",
        "crates/teloxide-core/src/types/update_policy.rs",
    ),
    "parse_mode_policy.rs": (
        "../../../crates/teloxide-core/src/adaptors/parse_mode_policy.rs",
        "crates/teloxide-core/src/adaptors/parse_mode_policy.rs",
    ),
    "cache_policy.rs": (
        "../../../crates/teloxide-core/src/adaptors/cache_me/policy.rs",
        "crates/teloxide-core/src/adaptors/cache_me/policy.rs",
    ),
}


def fail(message: str) -> None:
    raise SystemExit(f"UTF-16 production-source link: {message}")


def main() -> None:
    if len(sys.argv) != 2:
        fail("usage: check_utf16_source_link.py <repository-root>")

    root = Path(sys.argv[1]).resolve()
    for name, (expected_link, production_path) in EXPECTED_LINKS.items():
        source_link = root / "verification/utf16/src" / name
        production = root / production_path

        if not source_link.is_symlink():
            fail(f"{source_link} is not a symlink")
        target = os.readlink(source_link)
        if target != expected_link:
            fail(f"expected link target {expected_link!r}, found {target!r}")

        # The canonical production path, normalized lexically: `..` collapsed
        # without following symlinks. The link must denote exactly this path;
        # further redirection is not permitted by policy.
        expected_path = Path(os.path.normpath(source_link.parent / expected_link))

        try:
            resolved_link = source_link.resolve(strict=True)
            resolved_production = production.resolve(strict=True)
        except OSError as error:
            fail(f"cannot resolve production source: {error}")

        # Resolving both sides of the same textual target would stay equal
        # even when the production path was itself replaced by a symlink
        # pointing elsewhere. Comparing against the lexical canonical path
        # instead: any further symlink in the chain — at the production path
        # or beyond it — changes the resolved location and must fail, because
        # the verified content is the file at the canonical production path.
        if resolved_link != expected_path:
            fail(
                f"{source_link} resolves to {resolved_link}, "
                f"not the canonical production path {expected_path}"
            )

        # The canonical production path must itself be a regular file, not a
        # symlink or any other stand-in for the production source.
        if expected_path.is_symlink() or not expected_path.is_file():
            fail(f"{expected_path} is not a regular production file")

        print(f"PASS: {source_link.relative_to(root)} is the exact production-source symlink")


if __name__ == "__main__":
    main()
