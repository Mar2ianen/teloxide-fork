#!/usr/bin/env python3
"""Normalize EOF-only blank lines emitted by the pinned lean-rust extractor."""

from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GENERATED = (
    ROOT / "crates/teloxide-core/lean/External.lean",
    ROOT / "crates/teloxide-core/lean/LeanRustGen/Csimp.lean",
    ROOT / "crates/teloxide-core/lean/LeanRustGen/Extern/teloxide_utf16_verification.lean",
    ROOT / "crates/teloxide-core/lean/LeanRustGen/Obligation/teloxide_utf16_verification.lean",
)

for path in GENERATED:
    # A cache-hit build does not re-emit generated files. Normalization only
    # applies to files this build actually produced; the reviewed snapshot is
    # restored by the gate after the check.
    if not path.is_file():
        continue
    contents = path.read_bytes()
    normalized = contents.rstrip(b"\n") + b"\n"
    if contents != normalized:
        path.write_bytes(normalized)
