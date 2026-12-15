#!/usr/bin/env python3
"""Check kernel axioms and completeness of the Lean theorem audit."""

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
ENV_THEOREM = re.compile(
    r"UTF16_ENV_THEOREM (?P<visibility>public|private) "
    r"(?P<name>[A-Za-z0-9_.]+)"
)
ENV_NOT_THEOREM = re.compile(r"UTF16_ENV_NOT_THEOREM (?P<name>[A-Za-z0-9_.]+)")
ENV_UNTAGGED_THEOREM = re.compile(
    r"UTF16_ENV_UNTAGGED_THEOREM (?P<visibility>public|private) "
    r"(?P<name>[A-Za-z0-9_.]+)"
)
ENV_NO_SOURCE_RANGE = re.compile(r"UTF16_ENV_NO_SOURCE_RANGE (?P<name>[A-Za-z0-9_.]+)")
# A theorem/lemma declaration at the start of a line (optionally `private`).
# Attribute lines such as `@[utf16_audit]` precede the declaration on their
# own line, so the declaration keyword itself is still at line start.
THEOREM_DECLARATION = re.compile(r"^(?:private\s+)?(?:theorem|lemma)\b", re.MULTILINE)
IMPORT_COMMAND = re.compile(r"^\s*import\s+(?P<module>[A-Za-z0-9_.]+)", re.MULTILINE)
AUDITED_MODULES = re.compile(
    r"utf16AuditSourceModules\b.*?#\[(?P<modules>.*?)\]", re.DOTALL
)
AUDITED_MODULE_NAME = re.compile(r"`([A-Za-z0-9_.]+)")


def fail(message: str) -> None:
    raise SystemExit(f"UTF-16 Lean axiom audit: {message}")


def parse_audited_modules(audit_source: str) -> set[str]:
    """Return the module names hard-coded in `utf16AuditSourceModules`."""
    match = AUDITED_MODULES.search(audit_source)
    if match is None:
        fail(
            "cannot parse the utf16AuditSourceModules list in "
            f"{AUDIT_FILE}: definition or bracketed module list not found"
        )
    modules = AUDITED_MODULE_NAME.findall(match.group("modules"))
    if not modules:
        fail(f"utf16AuditSourceModules in {AUDIT_FILE} is empty")
    return set(modules)


def import_closure(
    direct_imports: list[str], module_sources: dict[str, str]
) -> set[str]:
    """Transitive import closure of the audit file.

    Imports are followed through every Lean module under `lean/`, not only
    `Spec/` and `Proofs/`: e.g. `Spec.DurableObjectCas` reaches the audit
    environment through `LeanRustGen.Obligation...`, which every
    `Proofs.*` module imports, and `Spec.AeneasLookup` likewise.
    """
    closure: set[str] = set()
    pending = list(direct_imports)
    while pending:
        module = pending.pop()
        if module in closure:
            continue
        closure.add(module)
        source = module_sources.get(module)
        if source is not None:
            pending.extend(IMPORT_COMMAND.findall(source))
    return closure


def check_audit_module_coverage(
    audit_source: str, lean_dir: Path = LEAN_DIR
) -> None:
    """Reject theorem-bearing modules outside the axiom audit.

    `utf16TheoremEnvironmentMarker` in AxiomAudit.lean silently returns
    `none` for declarations whose defining module is not in
    `utf16AuditSourceModules`, and the marker comparison in `main` can
    therefore never see theorems from a module that was never listed (or
    never imported into the audit environment). Close that escape hatch
    here: every `Spec/*.lean` / `Proofs/*.lean` file declaring a
    theorem/lemma at line start must be both imported (transitively) by
    AxiomAudit.lean and listed in `utf16AuditSourceModules`.
    Theorem-free modules (today e.g. Spec/EphemeralAddress.lean and
    Spec/MarkdownLink.lean) are not required, since they emit no markers.
    """
    audited = parse_audited_modules(audit_source)

    theorem_modules: list[tuple[str, Path]] = []
    for subtree in ("Spec", "Proofs"):
        for path in sorted((lean_dir / subtree).glob("*.lean")):
            try:
                source = path.read_text(encoding="utf-8")
            except OSError as error:
                fail(f"cannot read {path}: {error}")
            if THEOREM_DECLARATION.search(source):
                theorem_modules.append((f"{subtree}.{path.stem}", path))

    module_sources: dict[str, str] = {}
    for path in lean_dir.rglob("*.lean"):
        module = ".".join(path.relative_to(lean_dir).with_suffix("").parts)
        try:
            module_sources[module] = path.read_text(encoding="utf-8")
        except OSError as error:
            fail(f"cannot read {path}: {error}")
    closure = import_closure(IMPORT_COMMAND.findall(audit_source), module_sources)

    violations: list[str] = []
    for module, path in theorem_modules:
        reasons: list[str] = []
        if module not in audited:
            reasons.append("not listed in utf16AuditSourceModules")
        if module not in closure:
            reasons.append("not in the transitive import closure of AxiomAudit.lean")
        if reasons:
            try:
                display = str(path.relative_to(ROOT))
            except ValueError:
                display = str(path)
            violations.append(f"{display} ({module}): {'; '.join(reasons)}")
    if violations:
        fail(
            "theorem-bearing Lean modules escape the axiom audit "
            "(the environment marker silently returns none for unlisted "
            "modules):\n" + "\n".join(violations) + "\n"
            "Import each module from Proofs/AxiomAudit.lean (directly or "
            "transitively), add it to utf16AuditSourceModules there, and "
            "review its theorems against "
            "verification/utf16/expected-lean-axioms.toml."
        )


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

    audit_source = AUDIT_FILE.read_text(encoding="utf-8")
    # Before comparing emitted markers, ensure no theorem-bearing module
    # is invisible to the marker scan because it is unlisted/unimported.
    check_audit_module_coverage(audit_source)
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
    non_theorem_markers = ENV_NOT_THEOREM.findall(output)
    if non_theorem_markers:
        fail(
            "Lean audit attribute was applied to non-theorem declarations: "
            f"{non_theorem_markers!r}"
        )

    declarations_without_source_ranges = ENV_NO_SOURCE_RANGE.findall(output)
    if declarations_without_source_ranges:
        fail(
            "Lean audit attribute was applied to theorem declarations without "
            f"a source range: {declarations_without_source_ranges!r}"
        )

    untagged_declarations = [
        (match.group("visibility"), match.group("name"))
        for match in ENV_UNTAGGED_THEOREM.finditer(output)
    ]
    if untagged_declarations:
        fail(
            "Lean environment found relevant theorem declarations without "
            f"the `utf16_audit` attribute: {untagged_declarations!r}\n{output}"
        )

    environment_declarations = [
        (match.group("visibility"), match.group("name"))
        for match in ENV_THEOREM.finditer(output)
    ]
    environment_names = [name for _, name in environment_declarations]
    if len(environment_names) != len(set(environment_names)):
        fail(f"Lean environment emitted duplicate UTF-16 theorem markers: {environment_names!r}")

    declared_public = sorted(
        name for visibility, name in environment_declarations if visibility == "public"
    )
    declared_private = sorted(
        name for visibility, name in environment_declarations if visibility == "private"
    )
    if declared_public != sorted(expected_names):
        fail(
            "Lean environment public theorem set differs from the reviewed allowlist: "
            f"declared={declared_public!r}, expected={sorted(expected_names)!r}\n{output}"
        )
    if declared_private != expected_private:
        fail(
            "Lean environment private theorem set differs from the documented transitive set: "
            f"declared={declared_private!r}, expected={expected_private!r}\n{output}"
        )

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
            f"{len(declared_public)} public audited Lean theorems; "
        f"{len(expected_private)} private proof helpers are transitively covered"
    )
    if manifest.get("generated_external_axioms"):
        print(
            "PASS: generated External.lean axioms are declared, but none occur "
            "in an audited theorem's kernel dependency set"
        )


if __name__ == "__main__":
    main()
