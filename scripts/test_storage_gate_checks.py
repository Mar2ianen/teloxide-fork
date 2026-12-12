#!/usr/bin/env python3
"""Negative fixtures for the storage obligation gate (fail-closed checks).

Mutates copies of the reviewed lock/manifest in a scratch dir under
target/test-tmp and asserts check_storage_obligations.py rejects each
mutation: wrong status, injected sorryAx, dropped axiom, tampered proof
location. A `sorry` in the proof itself would inject `sorryAx` into
both the lock axiom set and the kernel `#print axioms` output, which
the exact-set comparisons in the obligations and axiom scripts reject.
"""

from __future__ import annotations

import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LOCK = ROOT / "verification/storage/lean-rust.lock"
SCRIPT = ROOT / "scripts/check_storage_obligations.py"
SCRATCH = ROOT / "target/test-tmp/storage-gate-fixtures"


def run_checker(lock_path: Path) -> subprocess.CompletedProcess:
    return subprocess.run(
        [sys.executable, str(SCRIPT), str(lock_path)],
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        check=False,
    )


def main() -> None:
    if SCRATCH.exists():
        shutil.rmtree(SCRATCH)
    SCRATCH.mkdir(parents=True)

    original = LOCK.read_text()

    def write_case(name: str, old: str, new: str) -> None:
        assert old in original, f"fixture anchor missing: {old!r}"
        path = SCRATCH / f"{name}.toml"
        path.write_text(original.replace(old, new, 1))
        result = run_checker(path)
        if result.returncode == 0:
            raise SystemExit(f"fixture {name}: checker unexpectedly PASSED")
        print(f"PASS (rejected): {name}: {result.stdout.strip().splitlines()[-1]}")

    write_case("status-proved", 'status = "axioms"', 'status = "proved"')
    write_case("sorryax-injected", '"propext", "teloxide_storage_verification.as_bytes_spec"',
               '"propext", "sorryAx", "teloxide_storage_verification.as_bytes_spec"')
    write_case("axiom-dropped", '"propext", ', "")
    write_case("proof-location", "lean/Proofs/Scopes.lean:183", "lean/Proofs/Missing.lean:183")
    write_case("proof-line-zero", "lean/Proofs/Scopes.lean:183", "lean/Proofs/Scopes.lean:0")

    # Baseline: the unmutated lock must pass.
    baseline = run_checker(LOCK)
    if baseline.returncode != 0:
        raise SystemExit(f"baseline lock unexpectedly rejected:\n{baseline.stdout}")
    print("PASS: baseline lock accepted")
    print("PASS: all storage gate negative fixtures rejected")


if __name__ == "__main__":
    main()
