#!/usr/bin/env python3
"""Fail closed unless oracle Lake dependency revs are committed and pinned.

The oracle manifest (verification/storage/oracle/lake-manifest.json) is
committed evidence: every git package it resolves must carry a concrete
rev, revs shared with the crates Lean workspace manifest must match
exactly, and the path-required Aeneas backend must be the pinned
checkout recorded in verification/storage/lean-rust.lock (asserted in
CI against the clone's HEAD; here against the crates manifest rev).
"""

from __future__ import annotations

import json
import re
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORACLE_MANIFEST = ROOT / "verification/storage/oracle/lake-manifest.json"
CRATES_MANIFEST = ROOT / "crates/teloxide-core/lean/lake-manifest.json"
LOCK = ROOT / "verification/storage/lean-rust.lock"


def fail(message: str) -> None:
    raise SystemExit(f"storage oracle manifest: {message}")


def load_json(path: Path) -> dict:
    try:
        return json.loads(path.read_text())
    except (OSError, json.JSONDecodeError) as error:
        fail(f"cannot read {path}: {error}")


def git_revs(manifest: dict, label: str) -> dict[str, str]:
    revs: dict[str, str] = {}
    for package in manifest.get("packages", []):
        if package.get("type") != "git":
            continue
        name = package.get("name", "")
        rev = package.get("rev", "")
        if not name or not re.fullmatch(r"[0-9a-f]{40}", rev or ""):
            fail(f"{label} manifest has a git package without a pinned 40-hex rev: {package!r}")
        if name in revs:
            fail(f"{label} manifest duplicates package {name!r}")
        revs[name] = rev
    return revs


def main() -> None:
    if len(sys.argv) != 1:
        fail("usage: check_storage_oracle_manifest.py")

    oracle = git_revs(load_json(ORACLE_MANIFEST), "oracle")
    crates = git_revs(load_json(CRATES_MANIFEST), "crates")
    if not oracle:
        fail("oracle manifest resolves no git packages")

    for name, rev in sorted(oracle.items()):
        if name in crates and crates[name] != rev:
            fail(
                f"package {name!r} rev drift: oracle={rev}, crates={crates[name]}"
            )

    try:
        lock = tomllib.loads(LOCK.read_text())
    except (OSError, tomllib.TOMLDecodeError) as error:
        fail(f"cannot read {LOCK}: {error}")
    pinned_aeneas = lock.get("aeneas", "")
    if "aeneas" not in crates:
        fail("crates manifest has no aeneas package")
    if crates["aeneas"] != pinned_aeneas:
        fail(
            f"crates aeneas rev {crates['aeneas']} != lean-rust.lock aeneas {pinned_aeneas}"
        )

    print(
        f"PASS: oracle manifest pins {len(oracle)} git packages; "
        f"shared revs match the crates manifest; aeneas pinned at {pinned_aeneas}"
    )


if __name__ == "__main__":
    main()
