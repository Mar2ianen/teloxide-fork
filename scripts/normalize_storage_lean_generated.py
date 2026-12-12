#!/usr/bin/env python3
"""Normalize storage-domain Lean generated artifacts after extract/check.

Extraction overwrites the filled external-function axioms with a stub,
so the committed template fill is restored; trailing blank lines at EOF
are normalized; and the shared `Csimp.lean` (deleted by the storage
extract because it is regenerated per harness) is restored to the
committed utf16 version. Idempotent; safe to run after every step.
"""

from __future__ import annotations

import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LEAN_DIR = ROOT / "crates/teloxide-core/lean"
MODEL_DIR = LEAN_DIR / "LeanRustGen/Model/teloxide_storage_verification"
TEMPLATE = MODEL_DIR / "FunsExternal_Template.lean"
FILLED = MODEL_DIR / "FunsExternal.lean"
CSIMP = LEAN_DIR / "LeanRustGen/Csimp.lean"

GENERATED = (
    LEAN_DIR / "LeanRustGen/Embed/teloxide_storage_verification/hb1a35a68f14e6962/scope_spec.lean",
    LEAN_DIR / "LeanRustGen/Extern/teloxide_storage_verification.lean",
    MODEL_DIR / "Funs.lean",
    MODEL_DIR / "Types.lean",
    LEAN_DIR / "LeanRustGen/Obligation/teloxide_storage_verification.lean",
)


def fail(message: str) -> None:
    raise SystemExit(f"storage Lean normalization: {message}")


def normalize_eof(path: Path) -> None:
    if not path.is_file():
        return
    contents = path.read_bytes()
    normalized = contents.rstrip(b"\n") + b"\n"
    if contents != normalized:
        path.write_bytes(normalized)


def restore_filled_externals() -> None:
    if not TEMPLATE.is_file():
        fail(f"external-function template is missing: {TEMPLATE}")
    FILLED.write_bytes(TEMPLATE.read_bytes())


def restore_csimp() -> None:
    if CSIMP.is_file():
        return
    result = subprocess.run(
        ["git", "show", "HEAD:crates/teloxide-core/lean/LeanRustGen/Csimp.lean"],
        cwd=ROOT,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    if result.returncode:
        fail(
            "shared Csimp.lean is missing and cannot be restored from HEAD: "
            + result.stderr.decode(errors="replace")
        )
    CSIMP.write_bytes(result.stdout)


def main() -> None:
    if len(sys.argv) != 1:
        fail("usage: normalize_storage_lean_generated.py")
    restore_filled_externals()
    restore_csimp()
    for path in GENERATED:
        normalize_eof(path)
    normalize_eof(FILLED)


if __name__ == "__main__":
    main()
