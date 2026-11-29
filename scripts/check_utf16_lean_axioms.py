#!/usr/bin/env python3
"""Check kernel-reported axioms for every declared UTF-16 Lean theorem."""

from __future__ import annotations

import re
import subprocess
import sys
import tomllib
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
LEAN_DIR = ROOT / "crates/teloxide-core/lean"
AUDIT_FILE = LEAN_DIR / "Proofs/AxiomAudit.lean"
MANIFEST_FILE = ROOT / "verification/utf16/expected-lean-axioms.toml"
THEOREM_DECLARATION = re.compile(
    r"^\s*(?P<private>private\s+)?theorem\s+(?P<name>[A-Za-z0-9_.]+)",
    re.MULTILINE,
)
AXIOM_RESULT = re.compile(
    r"^'(?P<name>[^']+)' depends on axioms: \[(?P<axioms>.*?)\]",
    re.MULTILINE | re.DOTALL,
)
NO_AXIOM_RESULT = re.compile(
    r"^'(?P<name>[^']+)' does not depend on any axioms$", re.MULTILINE
)
AUDIT_COMMAND = re.compile(
    r"^\s*#print axioms (?P<name>[A-Za-z0-9_.]+)\s*$", re.MULTILINE
)
NAMESPACE = re.compile(r"^\s*namespace\s+([A-Za-z0-9_.]+)\s*$", re.MULTILINE)


def fail(message: str) -> None:
    raise SystemExit(f"UTF-16 Lean axiom audit: {message}")


def qualified_declarations(path: Path) -> tuple[list[str], list[str]]:
    text = path.read_text(encoding="utf-8")
    namespaces = NAMESPACE.findall(text)
    if len(namespaces) != 1:
        fail(f"expected one namespace in {path.relative_to(ROOT)}, got {namespaces!r}")
    namespace = namespaces[0]
    public: list[str] = []
    private: list[str] = []
    for declaration in THEOREM_DECLARATION.finditer(text):
        qualified = f"{namespace}.{declaration.group('name')}"
        (private if declaration.group("private") else public).append(qualified)
    return public, private


def run_lean_audit() -> str:
    build = subprocess.run(
        ["lake", "build", "Proofs"],
        cwd=LEAN_DIR,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        check=False,
    )
    if build.returncode:
        fail(f"`lake build Proofs` failed:\n{build.stdout}")

    result = subprocess.run(
        ["lake", "env", "lean", "Proofs/AxiomAudit.lean"],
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
        fail("usage: python3 scripts/check_utf16_lean_axioms.py")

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

    expected_private = sorted(manifest.get("transitively_audited_private_theorems", []))
    declared_public: list[str] = []
    declared_private: list[str] = []
    for relative in (
        "crates/teloxide-core/lean/Spec/Utf16.lean",
        "crates/teloxide-core/lean/Spec/AeneasLookup.lean",
        "crates/teloxide-core/lean/Proofs/Utf16.lean",
    ):
        public, private = qualified_declarations(ROOT / relative)
        declared_public.extend(public)
        declared_private.extend(private)

    if sorted(declared_public) != sorted(expected_names):
        fail(
            "public theorem declaration set differs from the reviewed allowlist: "
            f"declared={sorted(declared_public)!r}, expected={sorted(expected_names)!r}"
        )
    if sorted(declared_private) != expected_private:
        fail(
            "private helper theorem set differs from the documented transitive set: "
            f"declared={sorted(declared_private)!r}, expected={expected_private!r}"
        )

    audit_source = AUDIT_FILE.read_text(encoding="utf-8")
    audit_names = AUDIT_COMMAND.findall(audit_source)
    if sorted(audit_names) != sorted(expected_names):
        fail(
            "AxiomAudit.lean command set differs from the manifest: "
            f"commands={sorted(audit_names)!r}, expected={sorted(expected_names)!r}"
        )

    external_source = (LEAN_DIR / "External.lean").read_text(encoding="utf-8")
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

    allowed = sorted(manifest.get("allowed_standard_axioms", []))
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
        f"{len(expected_names)} public UTF-16 theorems; "
        f"{len(expected_private)} private proof helpers are transitively covered"
    )
    if manifest.get("generated_external_axioms"):
        print(
            "PASS: generated External.lean axioms are declared, but none occur "
            "in an audited theorem's kernel dependency set"
        )


if __name__ == "__main__":
    main()
