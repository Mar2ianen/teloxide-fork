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
    contents = path.read_bytes()
    normalized = contents.rstrip(b"\n") + b"\n"
    if contents != normalized:
        path.write_bytes(normalized)
