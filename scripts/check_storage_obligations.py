#!/usr/bin/env python3
"""Fail closed unless the extracted storage proof lock matches its reviewed manifest.

Mirrors `check_utf16_obligations.py`, except the expected status is
`axioms`: the D5 increment-1 refinement depends on the three declared
semantic trust-boundary axioms (see expected-obligations.toml), so the
tool reports `axioms` rather than `proved`. The axiom set is compared
exactly; any drift is a trust-boundary change requiring approval.
"""

from __future__ import annotations

import re
import sys
import tomllib
from pathlib import Path


def fail(message: str) -> None:
    raise SystemExit(f"storage obligation manifest: {message}")


def read_toml(path: Path) -> dict:
    try:
        return tomllib.loads(path.read_text())
    except (OSError, tomllib.TOMLDecodeError) as error:
        fail(f"cannot read {path}: {error}")


def obligation_key(obligation: dict) -> tuple[str, str, str, str]:
    return (
        obligation.get("rust_model", ""),
        obligation.get("lean_model", ""),
        obligation.get("label", ""),
        obligation.get("spec", ""),
    )


def main() -> None:
    if len(sys.argv) != 2:
        fail("usage: check_storage_obligations.py <lean-rust.lock>")

    lock_path = Path(sys.argv[1])
    manifest_path = (
        Path(__file__).resolve().parents[1]
        / "verification/storage/expected-obligations.toml"
    )
    lock = read_toml(lock_path)
    manifest = read_toml(manifest_path)

    if manifest.get("version") != 1:
        fail(f"unsupported manifest version {manifest.get('version')!r}")

    expected = manifest.get("obligation", [])
    if not expected:
        fail("reviewed manifest contains no obligations")

    models = lock.get("model", [])
    actual_models = sorted((model.get("rust"), model.get("lean")) for model in models)
    expected_models = sorted(
        (item.get("rust_model"), item.get("lean_model")) for item in expected
    )
    if actual_models != expected_models:
        fail(
            "model set mismatch: "
            f"expected {expected_models!r}, found {actual_models!r}"
        )

    expected_items = {
        (item["rust_model"], item["lean_model"]): sorted(item.get("items", []))
        for item in expected
    }
    for model in models:
        model_key = (model.get("rust"), model.get("lean"))
        model_items = model.get("items", [])
        actual_items = sorted(item.get("rust", "") for item in model_items)
        if actual_items != expected_items[model_key]:
            fail(
                f"{model_key[0]} item set mismatch: "
                f"expected {expected_items[model_key]!r}, found {actual_items!r}"
            )

    actual_obligations: list[tuple[dict, dict]] = []
    for model in models:
        for obligation in model.get("obligation", []):
            actual_obligations.append((model, obligation))

    expected_keys = [obligation_key(item) for item in expected]
    actual_keys = [
        (
            model.get("rust", ""),
            model.get("lean", ""),
            obligation.get("label", ""),
            obligation.get("spec", ""),
        )
        for model, obligation in actual_obligations
    ]
    if sorted(actual_keys) != sorted(expected_keys):
        fail(
            "obligation set mismatch: "
            f"expected {sorted(expected_keys)!r}, found {sorted(actual_keys)!r}"
        )

    expected_by_key = {obligation_key(item): item for item in expected}
    for model, obligation in actual_obligations:
        key = (
            model.get("rust", ""),
            model.get("lean", ""),
            obligation.get("label", ""),
            obligation.get("spec", ""),
        )
        name = f"{key[0]} [{key[2]} -> {key[3]}]"
        if obligation.get("status") != "axioms":
            fail(f"{name} has status {obligation.get('status')!r}, expected 'axioms'")

        expected_axioms = sorted(expected_by_key[key].get("axioms", []))
        actual_axioms = obligation.get("axioms", [])
        if sorted(actual_axioms) != expected_axioms or len(actual_axioms) != len(set(actual_axioms)):
            fail(
                f"{name} axiom mismatch: expected {expected_axioms!r}, "
                f"found {actual_axioms!r}"
            )

        proof = obligation.get("proof", "")
        match = re.fullmatch(r"(lean/Proofs/[A-Za-z0-9_-]+\.lean):(\d+)", proof)
        if not match or int(match.group(2)) < 1:
            fail(f"{name} has missing or malformed proof location {proof!r}")
        proof_source = lock_path.parent / match.group(1)
        if not proof_source.is_file():
            fail(f"{name} proof source does not exist at {proof!r}")

    print(
        f"PASS: {len(actual_models)} expected models and "
        f"{len(actual_obligations)} obligations (axioms) match {manifest_path.name}"
    )


if __name__ == "__main__":
    main()
