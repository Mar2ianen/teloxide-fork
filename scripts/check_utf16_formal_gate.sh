#!/usr/bin/env bash
set -euo pipefail

repo="$(git rev-parse --show-toplevel)"
proof="$repo/crates/teloxide-core/lean/Proofs/Utf16.lean"
spec="$repo/crates/teloxide-core/lean/Spec/Utf16.lean"
lock="$repo/verification/utf16/lean-rust.lock"
production="$repo/crates/teloxide-core/src/types/utf16_offset.rs"
message_policy="$repo/crates/teloxide-core/src/types/message_policy.rs"
update_policy="$repo/crates/teloxide-core/src/types/update_policy.rs"
production_dialogue="$repo/crates/teloxide/src/dispatching/dialogue/get_or_default.rs"
dialogue_spec="$repo/crates/teloxide-core/lean/Spec/GetOrDefault.lean"
verification="$repo/verification/utf16"
report_dir="${UTF16_FORMAL_GATE_REPORT_DIR:-$repo/target/utf16-formal-gate/reports}"
mkdir -p "$report_dir"
tmp_root="$repo/target/utf16-formal-gate"
mkdir -p "$tmp_root"
tmp="$(mktemp -d "$tmp_root/mutation.XXXXXX")"
cp -p "$proof" "$tmp/Utf16.lean"
cp -p "$spec" "$tmp/Spec.Utf16.lean"
cp -p "$lock" "$tmp/lean-rust.lock"
cp -p "$production" "$tmp/utf16_offset.rs"
cp -p "$message_policy" "$tmp/message_policy.rs"
cp -p "$update_policy" "$tmp/update_policy.rs"
cp -p "$production_dialogue" "$tmp/get_or_default.rs"
cp -p "$dialogue_spec" "$tmp/Spec.GetOrDefault.lean"

restore_files() {
  cp -p "$tmp/Utf16.lean" "$proof"
  cp -p "$tmp/Spec.Utf16.lean" "$spec"
  cp -p "$tmp/lean-rust.lock" "$lock"
  cp -p "$tmp/utf16_offset.rs" "$production"
  cp -p "$tmp/message_policy.rs" "$message_policy"
  cp -p "$tmp/update_policy.rs" "$update_policy"
  cp -p "$tmp/get_or_default.rs" "$production_dialogue"
  cp -p "$tmp/Spec.GetOrDefault.lean" "$dialogue_spec"
  cmp -s "$proof" "$tmp/Utf16.lean"
  cmp -s "$spec" "$tmp/Spec.Utf16.lean"
  cmp -s "$lock" "$tmp/lean-rust.lock"
  cmp -s "$production" "$tmp/utf16_offset.rs"
  cmp -s "$message_policy" "$tmp/message_policy.rs"
  cmp -s "$update_policy" "$tmp/update_policy.rs"
  cmp -s "$production_dialogue" "$tmp/get_or_default.rs"
  cmp -s "$dialogue_spec" "$tmp/Spec.GetOrDefault.lean"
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
  local status=0
  cargo lean-rust check || status=$?
  python3 "$repo/scripts/normalize_utf16_lean_generated.py"
  return "$status"
)

strict_build() (
  cd "$verification"
  LEAN_RUST_REQUIRE=proved cargo build --locked
)

obligation_manifest_check() {
  python3 "$repo/scripts/check_utf16_obligations.py" "$lock"
}

lean_axiom_audit() {
  python3 "$repo/scripts/check_utf16_lean_axioms.py"
}

source_link_check() {
  python3 "$repo/scripts/check_utf16_source_link.py" "$repo"
}

lake_proof_build() (
  cd "$verification/lean"
  lake build Proofs
)

restore_files
run_success baseline-check lean_check
run_success baseline-obligation-manifest obligation_manifest_check
run_success baseline-production-source-link source_link_check
run_success baseline-strict-build strict_build
run_success baseline-lean-axiom-audit lean_axiom_audit

# A mathematical theorem that is independent of the extracted Rust
# obligations must still be rejected if it is replaced with `sorry`.
restore_files
python3 - "$spec" <<'PY'
from pathlib import Path
import sys

path = Path(sys.argv[1])
text = path.read_text()
start = text.index("theorem utf8Len_le_four")
proof_end = text.index(" := by", start) + len(" := by")
next_declaration = text.index(
    "\n@[utf16_audit]\ntheorem utf16Len_pos", proof_end
)
replacement = text[:proof_end] + "\n  sorry\n" + text[next_declaration:]
path.write_text(replacement)
PY
expect_failure auxiliary-mathematical-sorry 'sorryAx|axiom mismatch' lean_axiom_audit

# The environment scan must reject source theorems in audited modules even if
# they are accidentally added without the audit attribute.
restore_files
python3 - "$spec" <<'PY'
from pathlib import Path
import sys

path = Path(sys.argv[1])
text = path.read_text()
marker = "@[utf16_audit]\ntheorem utf8Len_pos"
if text.count(marker) != 1:
    raise SystemExit("expected one tagged UTF-8 length theorem")
untagged = """theorem utf16_formal_gate_untagged_theorem : True := by
  trivial

"""
path.write_text(text.replace(marker, untagged + marker, 1))
PY
expect_failure untagged-theorem-rejected \
  'untagged.*theorem|without.*utf16_audit' lean_axiom_audit

# A lockfile with a stale spec fingerprint must be rejected before proof status
# is considered.
restore_files
python3 - "$lock" <<'PY'
from pathlib import Path
import re
import sys

path = Path(sys.argv[1])
text = path.read_text()
model_start = text.index('rust = "crate::model_byte_range_in"')
match = re.search(r'spec_hash = "sha256:[0-9a-f]{64}"', text[model_start:])
if match is None:
    raise SystemExit("expected a recorded byte-range spec hash")
start = model_start + match.start()
end = model_start + match.end()
path.write_text(text[:start] + 'spec_hash = "sha256:' + ('0' * 64) + '"' + text[end:])
PY
expect_failure stale-lockfile 'source changed since.*extract|stale' lean_check

# The reviewed manifest rejects both unlisted models and extra obligations in
# an otherwise reviewed model.
restore_files
python3 - "$lock" "$tmp/unexpected-model.lock" <<'PY'
from pathlib import Path
import sys

source, destination = map(Path, sys.argv[1:])
destination.write_text(
    source.read_text()
    + '\n[[model]]\n'
    + 'rust = "crate::unexpected_model"\n'
    + 'lean = "teloxide_utf16_verification.unexpected_model"\n'
)
PY
expect_failure unexpected-model-manifest 'model set mismatch' \
  python3 "$repo/scripts/check_utf16_obligations.py" "$tmp/unexpected-model.lock"
python3 - "$lock" "$tmp/unexpected-obligation.lock" <<'PY'
from pathlib import Path
import sys

source, destination = map(Path, sys.argv[1:])
destination.write_text(
    source.read_text()
    + '\n[[model.obligation]]\n'
    + 'label = "unexpected"\n'
    + 'spec = "utf16_spec.unexpected"\n'
)
PY
expect_failure unexpected-obligation-manifest 'obligation set mismatch' \
  python3 "$repo/scripts/check_utf16_obligations.py" "$tmp/unexpected-obligation.lock"

# Test the stale-link guard against an isolated fixture, not by replacing the
# reviewed symlink in the working tree.
restore_files
stale_link_root="$tmp/stale-link-root"
mkdir -p "$stale_link_root/verification/utf16/src" \
  "$stale_link_root/crates/teloxide-core/src/types"
printf 'fixture\n' >"$stale_link_root/crates/teloxide-core/src/types/utf16_offset.rs"
printf 'fixture\n' >"$stale_link_root/crates/teloxide-core/src/types/message_entity.rs"
ln -s ../../../crates/teloxide-core/src/types/message_entity.rs \
  "$stale_link_root/verification/utf16/src/utf16_offset.rs"
expect_failure stale-production-source-link 'expected link target|resolves to' \
  python3 "$repo/scripts/check_utf16_source_link.py" "$stale_link_root"

# A missing range refinement theorem is distinct from an unfinished `sorry` proof.
restore_files
python3 - "$proof" <<'PY'
from pathlib import Path
import sys

path = Path(sys.argv[1])
text = path.read_text()
start = text.index("theorem model_byte_range_in.proof.refines :")
end = text.index("/-- Compose the Aeneas refinement", start)
line_start = text.rfind("\n", 0, start) + 1
attribute_line_start = text.rfind("\n", 0, line_start - 1) + 1
if text[attribute_line_start:line_start].strip() != "@[utf16_audit]":
    raise SystemExit("expected the range theorem audit attribute before deletion")
start = attribute_line_start
path.write_text(text[:start] + text[end:])
PY
run_success missing-range-proof-check lean_check
if ! grep -Eq 'status = "(missing|failed)"' "$lock"; then
  cat "$report_dir/missing-range-proof-check.log"
  echo "FAIL: removed range theorem was not recorded as missing or failed" >&2
  exit 1
fi
expect_failure missing-range-proof-manifest 'status|obligation' obligation_manifest_check
expect_failure missing-range-proof-strict-build 'not proved|missing|failed' strict_build

# An axiom hidden in an auxiliary theorem must propagate to the dependent range
# refinement's kernel axiom report and fail the reviewed manifest.
restore_files
python3 - "$proof" <<'PY'
from pathlib import Path
import sys

path = Path(sys.argv[1])
text = path.read_text()
marker = "@[step, utf16_audit]\ntheorem utf16_offset.byte_offset_in.spec"
end_marker = "\n@[step, utf16_audit]\ntheorem utf16_offset.byte_range_in.spec"
if text.count(marker) != 1 or text.count(end_marker) != 1:
    raise SystemExit("expected one offset helper spec before the range helper spec")
axiom = """axiom utf16_formal_gate_injected_auxiliary_axiom
    (boundaries : Slice (Usize × Usize)) (utf16 : Usize)
    (hsorted : Teloxide.Utf16.strictlyIncreasing boundaries utf16) :
    utf16_offset.byte_offset_in boundaries utf16
      ⦃ result => result = Teloxide.Utf16.byteOffset boundaries utf16 ⦄

"""
text = text.replace(marker, axiom + marker, 1)
start = text.index("theorem utf16_offset.byte_offset_in.spec")
proof_start = text.index(" := by", start) + len(" := by")
end = text.index(end_marker, proof_start)
text = text[:proof_start] + (
    "\n  exact utf16_formal_gate_injected_auxiliary_axiom boundaries utf16 hsorted\n"
) + text[end:]
if "@[step, utf16_audit]\ntheorem utf16_offset.byte_offset_in.spec" not in text:
    raise SystemExit("body replacement did not preserve the theorem audit attributes")
path.write_text(text)
PY
run_success transitive-axiom-check lean_check
if ! grep -Fq 'utf16_formal_gate_injected_auxiliary_axiom' "$lock"; then
  cat "$report_dir/transitive-axiom-check.log"
  echo "FAIL: transitive injected axiom was not recorded in the lockfile" >&2
  exit 1
fi
expect_failure transitive-axiom-manifest 'axiom mismatch|status.*axioms' obligation_manifest_check
expect_failure transitive-axiom-strict-build 'not proved|axiom' strict_build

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

# The message dispatch/ownership obligations must be linked to the production
# helper; changing its alias policy invalidates the extraction lock.
restore_files
python3 - "$message_policy" <<'PY'
from pathlib import Path
import sys

path = Path(sys.argv[1])
text = path.read_text()
old = "(ANIMATION, conflicting)"
if text.count(old) != 1:
    raise SystemExit("expected exactly one canonical animation alias result")
path.write_text(text.replace(old, "(DOCUMENT, conflicting)", 1))
PY
expect_failure message-policy-source-change \
  'source changed since.*extract|stale' lean_check

# The update policy obligations are linked to the production helper as well.
restore_files
python3 - "$update_policy" <<'PY'
from pathlib import Path
import sys

path = Path(sys.argv[1])
text = path.read_text()
old = "UpdateIdState::Missing => UpdateIdState::Unique(value),"
if text.count(old) != 1:
    raise SystemExit("expected exactly one unique update-id transition")
path.write_text(
    text.replace(old, "UpdateIdState::Missing => UpdateIdState::Duplicate,", 1)
)
PY
expect_failure update-policy-source-change \
  'source changed since.*extract|stale' lean_check

# The dialogue get_or_default obligations are linked to the production helper
# through the source-linked symlink. This mutation checks SOURCE FRESHNESS
# only: changing the helper body invalidates the extraction lock, so the stale
# extraction cannot pass the strict build. It is NOT a semantic rejection --
# for the u64 instance the mutated tuple is observationally equivalent, and
# rejection of the policy itself is covered by the spec-drift scenario below.
restore_files
python3 - "$production_dialogue" <<'PY'
from pathlib import Path
import sys

path = Path(sys.argv[1])
text = path.read_text()
old = "    (default.clone(), default)"
if text.count(old) != 1:
    raise SystemExit("expected exactly one fresh_policy store/return tuple")
path.write_text(text.replace(old, "    (default.clone(), default.clone())", 1))
PY
expect_failure get-or-default-source-change \
  'source changed since.*extract|stale' lean_check

# The embedded u64 wrapper DELEGATES to the canonical independent spec
# (Teloxide.GetOrDefault.freshPolicy), so a change to that spec must invalidate
# the refinement itself. The drift renames the canonical definition while
# keeping the spec file self-consistent: for a generic-a pair-identity policy
# every same-signature body is semantically equal, so the decisive drift is
# breaking the canonical link -- the delegating wrapper must fail to compile
# (unknown constant) instead of quietly keeping a self-contained copy proven.
restore_files
python3 - "$dialogue_spec" <<'PY'
from pathlib import Path
import sys

path = Path(sys.argv[1])
text = path.read_text()
old = """def freshPolicy {α : Type} (fresh : α) : α × α :=
  (fresh, fresh)"""
if text.count(old) != 1:
    raise SystemExit("expected exactly one canonical freshPolicy definition")
text = text.replace(old, """def freshPolicyCanonicalDrift {α : Type} (fresh : α) : α × α :=
  (fresh, fresh)""", 1)
old_thm = "    freshPolicy fresh = (fresh, fresh) := rfl"
if text.count(old_thm) != 1:
    raise SystemExit("expected exactly one canonical pair-identity theorem")
path.write_text(
    text.replace(old_thm, "    freshPolicyCanonicalDrift fresh = (fresh, fresh) := rfl", 1)
)
PY
expect_failure get-or-default-spec-drift \
  'unknown constant.*GetOrDefault\.freshPolicy|Teloxide\.GetOrDefault\.freshPolicy' lean_check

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

# Keep the unfinished range-proof case as a separate regression check.
restore_files
python3 - "$proof" <<'PY'
from pathlib import Path
import sys

path = Path(sys.argv[1])
text = path.read_text()
start = text.index("theorem model_byte_range_in.proof.refines :")
end = text.index("/-- Compose the Aeneas refinement", start)
declaration = text[start:end]
marker = " := by"
proof_start = declaration.index(marker)
mutated = declaration[: proof_start + len(marker)] + "\n  sorry\n\n"
path.write_text(text[:start] + mutated + text[end:])
PY
run_success sorry-range-proof-check lean_check
if ! grep -Fq 'status = "sorry"' "$lock"; then
  cat "$report_dir/sorry-range-proof-check.log"
  echo "FAIL: range `sorry` mutation was not recorded" >&2
  exit 1
fi
expect_failure sorry-range-proof-manifest 'status|obligation' obligation_manifest_check
expect_failure sorry-range-proof-strict-build 'sorry|unproved|not proved' strict_build

restore_files
run_success restored-final-check lean_check
run_success restored-final-obligation-manifest obligation_manifest_check
run_success restored-final-production-source-link source_link_check
run_success restored-final-strict-build strict_build
run_success restored-final-lean-axiom-audit lean_axiom_audit
cmp -s "$proof" "$tmp/Utf16.lean"
cmp -s "$spec" "$tmp/Spec.Utf16.lean"
cmp -s "$lock" "$tmp/lean-rust.lock"
cmp -s "$production" "$tmp/utf16_offset.rs"
printf 'Finished: %s\n' "$(date --iso-8601=seconds)" >>"$summary"
printf 'PASS: all negative scenarios rejected; all source and lock files restored\n' |
  tee -a "$summary"
rm -rf -- "$tmp"
trap - EXIT
