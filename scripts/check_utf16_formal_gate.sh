#!/usr/bin/env bash
set -euo pipefail

repo="$(git rev-parse --show-toplevel)"
proof="$repo/crates/teloxide-core/lean/Proofs/Utf16.lean"
lock="$repo/verification/utf16/lean-rust.lock"
production="$repo/crates/teloxide-core/src/types/utf16_offset.rs"
verification="$repo/verification/utf16"
report_dir="${UTF16_FORMAL_GATE_REPORT_DIR:-$repo/target/utf16-formal-gate/reports}"
mkdir -p "$report_dir"
tmp_root="$repo/target/utf16-formal-gate"
mkdir -p "$tmp_root"
tmp="$(mktemp -d "$tmp_root/mutation.XXXXXX")"
cp -p "$proof" "$tmp/Utf16.lean"
cp -p "$lock" "$tmp/lean-rust.lock"
cp -p "$production" "$tmp/utf16_offset.rs"

restore_files() {
  cp -p "$tmp/Utf16.lean" "$proof"
  cp -p "$tmp/lean-rust.lock" "$lock"
  cp -p "$tmp/utf16_offset.rs" "$production"
  cmp -s "$proof" "$tmp/Utf16.lean"
  cmp -s "$lock" "$tmp/lean-rust.lock"
  cmp -s "$production" "$tmp/utf16_offset.rs"
}

cleanup() {
  restore_files
  rm -rf -- "$tmp"
}
trap cleanup EXIT

summary="$report_dir/formal-gate-negative-tests.txt"
{
  printf 'UTF-16 formal-gate negative tests\n'
  printf 'Started: %s\n' "$(date --iso-8601=seconds)"
  printf 'Branch: %s\n' "$(git -C "$repo" branch --show-current)"
  printf 'Command: bash scripts/check_utf16_formal_gate.sh\n\n'
} >"$summary"

run_success() {
  local name="$1"
  shift
  local log="$report_dir/$name.log"
  if "$@" >"$log" 2>&1; then
    printf 'PASS: %s succeeded as expected\n' "$name" | tee -a "$summary"
  else
    local status=$?
    cat "$log"
    printf 'FAIL: %s unexpectedly exited %s\n' "$name" "$status" >&2
    return 1
  fi
}

expect_failure() {
  local name="$1"
  local pattern="$2"
  shift 2
  local log="$report_dir/$name.log"
  local status
  if "$@" >"$log" 2>&1; then
    cat "$log"
    printf 'FAIL: %s unexpectedly succeeded\n' "$name" >&2
    return 1
  else
    status=$?
  fi
  if ! grep -Eiq "$pattern" "$log"; then
    cat "$log"
    printf 'FAIL: %s failed for an unexpected reason (exit %s)\n' "$name" "$status" >&2
    return 1
  fi
  printf 'PASS: %s rejected (exit %s)\n' "$name" "$status" | tee -a "$summary"
}

lean_check() (
  cd "$verification"
  cargo lean-rust check
)

strict_build() (
  cd "$verification"
  LEAN_RUST_REQUIRE=proved cargo build --locked
)

lake_proof_build() (
  cd "$verification/lean"
  lake build Proofs
)

restore_files
run_success baseline-check lean_check
run_success baseline-strict-build strict_build

# A lockfile with a stale spec fingerprint must be rejected before proof status
# is considered.
restore_files
python3 - "$lock" <<'PY'
from pathlib import Path
import sys

path = Path(sys.argv[1])
text = path.read_text()
old = 'spec_hash = "sha256:165217524dc356dc9ad7381529cd6cd6d3a07d915e508fabd150c52dc7aca5c9"'
new = 'spec_hash = "sha256:' + ('0' * 64) + '"'
if text.count(old) != 1:
    raise SystemExit("expected exactly one recorded UTF-16 spec hash")
path.write_text(text.replace(old, new, 1))
PY
expect_failure stale-lockfile 'source changed since.*extract|stale' lean_check

# A missing refinement theorem is distinct from an unfinished `sorry` proof.
restore_files
python3 - "$proof" <<'PY'
from pathlib import Path
import sys

path = Path(sys.argv[1])
text = path.read_text()
start = text.index("theorem model_byte_offset_in.proof.refines :")
end = text.index("/-- Compose the Aeneas refinement", start)
path.write_text(text[:start] + text[end:])
PY
run_success missing-proof-check lean_check
if ! grep -Eq 'status = "(missing|failed)"' "$lock"; then
  cat "$report_dir/missing-proof-check.log"
  echo "FAIL: removed theorem was not recorded as missing or failed" >&2
  exit 1
fi
expect_failure missing-proof-strict-build 'not proved|missing|failed' strict_build

# An explicit project axiom used to discharge the refinement must not be
# classified as a kernel-checked proof.
restore_files
python3 - "$proof" <<'PY'
from pathlib import Path
import sys

path = Path(sys.argv[1])
text = path.read_text()
marker = "theorem model_byte_offset_in.proof.refines :"
if text.count(marker) != 1:
    raise SystemExit("expected exactly one refinement theorem")
text = text.replace(
    marker,
    "axiom utf16_formal_gate_injected_axiom : "
    "model_byte_offset_in.obligation.refines\n\n" + marker,
    1,
)
start = text.index(marker)
proof_start = text.index(" := by", start) + len(" := by")
end = text.index("/-- Compose the Aeneas refinement", proof_start)
text = text[:proof_start] + "\n  exact utf16_formal_gate_injected_axiom\n\n" + text[end:]
path.write_text(text)
PY
run_success extra-axiom-check lean_check
if ! grep -Fq 'utf16_formal_gate_injected_axiom' "$lock"; then
  cat "$report_dir/extra-axiom-check.log"
  echo "FAIL: injected axiom was not recorded in the lockfile" >&2
  exit 1
fi
expect_failure extra-axiom-strict-build 'not proved|axiom' strict_build

# The lock records the production lookup body. A semantic change to that body
# must invalidate the extraction before the strict build can accept it.
restore_files
python3 - "$production" <<'PY'
from pathlib import Path
import sys

path = Path(sys.argv[1])
text = path.read_text()
old = "return Some(byte);"
if text.count(old) != 1:
    raise SystemExit("expected exactly one successful production lookup return")
path.write_text(text.replace(old, "return Some(boundary);", 1))
PY
expect_failure production-lookup-change 'source changed since.*extract|stale' lean_check

# Break the recursive measure itself, rather than merely replacing its proof.
restore_files
python3 - "$proof" <<'PY'
from pathlib import Path
import sys

path = Path(sys.argv[1])
text = path.read_text()
old = "termination_by high.val - low.val"
if text.count(old) != 1:
    raise SystemExit("expected exactly one binary-search loop termination measure")
path.write_text(text.replace(old, "termination_by low.val", 1))
PY
expect_failure termination-violation-lake-build 'termination|decreasing|not well founded|scalar_tac failed to prove' lake_proof_build
run_success termination-violation-check lean_check
expect_failure termination-violation-strict-build 'not proved|failed' strict_build

# Keep the unfinished-proof case as a separate regression check.
restore_files
python3 - "$proof" <<'PY'
from pathlib import Path
import sys

path = Path(sys.argv[1])
text = path.read_text()
start = text.index("theorem model_byte_offset_in.proof.refines :")
end = text.index("/-- Compose the Aeneas refinement", start)
declaration = text[start:end]
marker = " := by"
proof_start = declaration.index(marker)
mutated = declaration[: proof_start + len(marker)] + "\n  sorry\n\n"
path.write_text(text[:start] + mutated + text[end:])
PY
run_success sorry-proof-check lean_check
if ! grep -Fq 'status = "sorry"' "$lock"; then
  cat "$report_dir/sorry-proof-check.log"
  echo "FAIL: `sorry` mutation was not recorded" >&2
  exit 1
fi
expect_failure sorry-proof-strict-build 'sorry|unproved|not proved' strict_build

restore_files
run_success restored-final-check lean_check
run_success restored-final-strict-build strict_build
cmp -s "$proof" "$tmp/Utf16.lean"
cmp -s "$lock" "$tmp/lean-rust.lock"
cmp -s "$production" "$tmp/utf16_offset.rs"
printf 'Finished: %s\n' "$(date --iso-8601=seconds)" >>"$summary"
printf 'PASS: all negative scenarios rejected; all source and lock files restored\n' |
  tee -a "$summary"
rm -rf -- "$tmp"
trap - EXIT
