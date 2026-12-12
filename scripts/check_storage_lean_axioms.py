#!/usr/bin/env python3
"""Check kernel axioms of the storage refinement theorem against the manifest.

Runs `#print axioms` on the audited theorem (Proofs/StorageAxiomAudit.lean)
and requires the reported set to equal the reviewed manifest exactly and
to stay within standard + declared semantic axioms.
"""

from __future__ import annotations

import re
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LEAN_DIR = ROOT / "crates/teloxide-core/lean"
AUDIT_FILE = LEAN_DIR / "Proofs/StorageAxiomAudit.lean"
MANIFEST_FILE = ROOT / "verification/storage/expected-lean-axioms.toml"
AXIOM_RESULT = re.compile(
    r"^'(?P<name>[^']+)' depends on axioms: \[(?P<axioms>.*?)\]",
    re.MULTILINE | re.DOTALL,
)
NO_AXIOM_RESULT = re.compile(
    r"^'(?P<name>[^']+)' does not depend on any axioms$", re.MULTILINE
)


def fail(message: str) -> None:
    raise SystemExit(f"storage Lean axiom audit: {message}")


def run_lean_audit() -> str:
    build = subprocess.run(
        ["lake", "build", "Proofs.Scopes"],
        cwd=LEAN_DIR,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        check=False,
    )
    if build.returncode:
        fail(f"`lake build Proofs.Scopes` failed:\n{build.stdout}")

    result = subprocess.run(
        ["lake", "env", "lean", "Proofs/StorageAxiomAudit.lean"],
        cwd=LEAN_DIR,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        check=False,
    )
    if result.returncode:
        fail(f"Lean axiom query failed:\n{result.stdout}")
    return result.stdout


def main() -> None:
    if len(sys.argv) != 1:
        fail("usage: python3 scripts/check_storage_lean_axioms.py")

    try:
        manifest = tomllib.loads(MANIFEST_FILE.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError) as error:
        fail(f"cannot read {MANIFEST_FILE}: {error}")
    if manifest.get("version") != 1:
        fail(f"unsupported manifest version {manifest.get('version')!r}")

    expected = manifest.get("theorem", [])
    if not expected:
        fail("theorem allowlist is empty")
    expected_names = [entry.get("name", "") for entry in expected]
    if len(expected_names) != len(set(expected_names)) or "" in expected_names:
        fail("theorem allowlist contains an empty or duplicate name")

    audit_source = AUDIT_FILE.read_text(encoding="utf-8")
    audit_commands = re.findall(
        r"^\s*#print axioms ([A-Za-z0-9_.]+)\s*$", audit_source, re.MULTILINE
    )
    if sorted(audit_commands) != sorted(expected_names):
        fail(
            "audit file command set differs from the manifest: "
            f"commands={sorted(audit_commands)!r}, expected={sorted(expected_names)!r}"
        )

    external_source = (
        LEAN_DIR / "LeanRustGen/Model/teloxide_storage_verification/FunsExternal.lean"
    ).read_text(encoding="utf-8")
    for axiom in manifest.get("generated_external_axioms", []):
        if not re.search(rf"^\s*axiom\s+{re.escape(axiom)}\b", external_source, re.MULTILINE):
            fail(f"documented generated external axiom {axiom!r} is absent")

    output = run_lean_audit()
    actual: dict[str, list[str]] = {}
    for match in AXIOM_RESULT.finditer(output):
        actual[match.group("name")] = sorted(
            item.strip() for item in match.group("axioms").replace("\n", " ").split(",")
        )
    for match in NO_AXIOM_RESULT.finditer(output):
        actual[match.group("name")] = []

    if set(actual) != set(expected_names):
        fail(
            "Lean output theorem set differs from the manifest: "
            f"reported={sorted(actual)!r}, expected={sorted(expected_names)!r}\n{output}"
        )

    allowed = sorted(
        manifest.get("allowed_standard_axioms", [])
        + manifest.get("allowed_semantic_axioms", [])
        + manifest.get("generated_external_axioms", [])
    )
    for entry in expected:
        name = entry["name"]
        observed = actual[name]
        reviewed = sorted(entry.get("axioms", []))
        if observed != reviewed:
            fail(f"{name} axiom mismatch: reviewed={reviewed!r}, Lean={observed!r}")
        unapproved = sorted(set(observed) - set(allowed))
        if unapproved:
            fail(f"{name} depends on unapproved axioms {unapproved!r}")

    print(
        f"PASS: kernel-reported axioms match the allowlist for "
        f"{len(expected_names)} audited Lean theorem(s) (standard + "
        f"{len(manifest.get('allowed_semantic_axioms', []))} declared semantic)"
    )


if __name__ == "__main__":
    main()
