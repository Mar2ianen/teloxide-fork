#!/usr/bin/env bash
set -euo pipefail

# Exit status reserved for infrastructure failures: a failing guard, warm-up
# build, normalization or restoration. It is distinct from the plain exit 1
# of an expected semantic rejection so that a negative scenario can never
# pass because the environment broke the restoration machinery around it.
GATE_INFRA_STATUS=3

repo="$(git rev-parse --show-toplevel)"
proof="$repo/crates/teloxide-core/lean/Proofs/Utf16.lean"
spec="$repo/crates/teloxide-core/lean/Spec/Utf16.lean"
lock="$repo/verification/utf16/lean-rust.lock"
production="$repo/crates/teloxide-core/src/types/utf16_offset.rs"
message_policy="$repo/crates/teloxide-core/src/types/message_policy.rs"
update_policy="$repo/crates/teloxide-core/src/types/update_policy.rs"
production_dialogue="$repo/crates/teloxide/src/dispatching/dialogue/get_or_default.rs"
dialogue_spec="$repo/crates/teloxide-core/lean/Spec/GetOrDefault.lean"
cache_policy="$repo/crates/teloxide-core/src/adaptors/cache_me/policy.rs"
cache_spec="$repo/crates/teloxide-core/lean/Spec/CacheInvalidation.lean"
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
cp -p "$cache_policy" "$tmp/cache_policy.rs"
cp -p "$cache_spec" "$tmp/Spec.CacheInvalidation.lean"

# Restores every tracked source from the recovery directory and verifies
# each copy byte-for-byte. Every command's status is accumulated explicitly:
# this function is also called from `||` chains and trap handlers where
# errexit is suppressed, so an early failure must never be masked by a later
# successful command.
restore_files() {
  local status=0
  cp -p "$tmp/Utf16.lean" "$proof" || status=1
  cp -p "$tmp/Spec.Utf16.lean" "$spec" || status=1
  cp -p "$tmp/lean-rust.lock" "$lock" || status=1
  cp -p "$tmp/utf16_offset.rs" "$production" || status=1
  cp -p "$tmp/message_policy.rs" "$message_policy" || status=1
  cp -p "$tmp/update_policy.rs" "$update_policy" || status=1
  cp -p "$tmp/get_or_default.rs" "$production_dialogue" || status=1
  cp -p "$tmp/Spec.GetOrDefault.lean" "$dialogue_spec" || status=1
  cp -p "$tmp/cache_policy.rs" "$cache_policy" || status=1
  cp -p "$tmp/Spec.CacheInvalidation.lean" "$cache_spec" || status=1
  cmp -s "$proof" "$tmp/Utf16.lean" || status=1
  cmp -s "$spec" "$tmp/Spec.Utf16.lean" || status=1
  cmp -s "$lock" "$tmp/lean-rust.lock" || status=1
  cmp -s "$production" "$tmp/utf16_offset.rs" || status=1
  cmp -s "$message_policy" "$tmp/message_policy.rs" || status=1
  cmp -s "$update_policy" "$tmp/update_policy.rs" || status=1
  cmp -s "$production_dialogue" "$tmp/get_or_default.rs" || status=1
  cmp -s "$dialogue_spec" "$tmp/Spec.GetOrDefault.lean" || status=1
  cmp -s "$cache_policy" "$tmp/cache_policy.rs" || status=1
  cmp -s "$cache_spec" "$tmp/Spec.CacheInvalidation.lean" || status=1
  if [ "$status" -ne 0 ]; then
    echo "restore_files: restoration failed; recovery data kept at $tmp" >&2
    return 1
  fi
  return 0
}

restore_between_scenarios() {
  local scenario="$1"
  if ! restore_files; then
    printf 'INFRA-FAIL: restoration after %s failed; terminating the sequence\n' \
      "$scenario" >&2
    exit "$GATE_INFRA_STATUS"
  fi
}


run_success() {
  local name="$1"
  shift
  local log="$report_dir/$name.log"
  if "$@" >"$log" 2>&1; then
    printf 'PASS: %s succeeded as expected\n' "$name" | tee -a "$summary"
  else
    local status=$?
    cat "$log"
    if [ "$status" -eq "$GATE_INFRA_STATUS" ]; then
      printf 'INFRA-FAIL: %s failed with infrastructure status %s; terminating the sequence\n' \
        "$name" "$status" >&2
      exit "$GATE_INFRA_STATUS"
    fi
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
  # An infrastructure failure must never be mistaken for the expected
  # semantic rejection, and it terminates the whole sequence: the recovery
  # state of the tree is no longer trustworthy, so continuing would compare
  # later scenarios against a corrupt baseline.
  if [ "$status" -ne 1 ]; then
    cat "$log"
    printf 'INFRA-FAIL: %s exited %s instead of semantic status 1; terminating the sequence\n' \
      "$name" "$status" >&2
    exit "$GATE_INFRA_STATUS"
  fi
  if ! grep -Eiq "$pattern" "$log"; then
    cat "$log"
    printf 'FAIL: %s failed for an unexpected reason (exit %s)\n' "$name" "$status" >&2
    return 1
  fi
  printf 'PASS: %s rejected (exit %s)\n' "$name" "$status" | tee -a "$summary"
}

# Cache-key configuration, isolated here (root cause):
#
# lean-rust-build computes the `extra` part of every cache key as
# sha256(lean/LeanRustGen/Csimp.lean), or as the empty string when that file
# does not exist (lean_rust_build::Builder::csimp_key). The external
# `cargo lean-rust extract`/`check` commands always use the empty string. A
# plain build with Csimp.lean present therefore computes csimp-tagged keys
# and prunes the csimp-free entries that extract/check need ("lean! block
# ... is not generated").
#
# This gate runs every Rust build in the configuration where
# verification/utf16/lean/LeanRustGen/Csimp.lean is absent, which is *the
# same* configuration the extract/check commands use: both then derive the
# empty `extra`, so the keys agree on any machine and the cache written by
# `cargo build -p teloxide-utf16-verification` is exactly what
# `cargo lean-rust check` resolves. This is not a third configuration: no
# obligation in this stack depends on the file's contents (it carries only
# generated @[extern] annotations; the Proofs/Spec sources never reference
# it), so the presence/absence of the file changes no proof obligation --
# only which cache keys are computed.
#
# Two distinct files must not be confused here:
# - verification/utf16/lean/LeanRustGen/Csimp.lean -- a generated artifact,
#   not tracked in git; this is the file the guard moves aside and restores;
# - crates/teloxide-core/lean/LeanRustGen/Csimp.lean -- a checked-in file of
#   the separate core proof stack, which this gate neither touches nor
#   guards.
# The guarded file is restored on every exit path, and if restoration ever
# fails, the recovery copy is kept on disk instead of being deleted.
gate_move_csimp_aside() {
  if [ -e "$tmp/guarded-Csimp.lean" ]; then
    # A recovery copy that is still present means the previous restoration
    # failed. Refuse to guard again: moving the live file aside now would
    # discard the only evidence of what the previous guard saw and could
    # leave the tree with neither copy in place.
    echo "gate_move_csimp_aside: recovery copy still exists at" \
      "$tmp/guarded-Csimp.lean; the previous restoration failed; refusing to guard again" >&2
    return 1
  fi
  if [ -e "$verification/lean/LeanRustGen/Csimp.lean" ]; then
    mv "$verification/lean/LeanRustGen/Csimp.lean" "$tmp/guarded-Csimp.lean" || return 1
  fi
  return 0
}

gate_restore_csimp() {
  local target="$verification/lean/LeanRustGen/Csimp.lean"
  if [ -e "$tmp/guarded-Csimp.lean" ]; then
    # Copy first and verify the result byte-for-byte; only a verified
    # restoration removes the recovery copy, so a failed restoration always
    # leaves the last known good copy on disk. Plain copy/compare is used
    # instead of an atomic rename so the contract holds even when the
    # recovery directory and the target tree are on different filesystems.
    cp -p "$tmp/guarded-Csimp.lean" "$target" || return 1
    cmp -s "$target" "$tmp/guarded-Csimp.lean" || return 1
    rm -f "$tmp/guarded-Csimp.lean" || return 1
  fi
  return 0
}

# NOTE: the functions below are invoked in `if` conditions, which suppresses
# errexit inside them; every command therefore checks its status explicitly
# and fails closed. The only semantic exit of `lean_check` and `strict_build`
# is a failing proof check or strict build (status 1); every infrastructure
# failure exits with $GATE_INFRA_STATUS and is never conflated with an
# expected rejection.
lean_check() (
  cd "$verification" || {
    echo "lean_check: could not enter the verification directory" >&2
    return "$GATE_INFRA_STATUS"
  }
  local status=0
  if ! gate_move_csimp_aside; then
    echo "lean_check: could not guard Csimp.lean" >&2
    return "$GATE_INFRA_STATUS"
  fi
  if ! cargo build -q --locked -p teloxide-utf16-verification; then
    echo "lean_check: warm-up build failed" >&2
    gate_restore_csimp || {
      echo "lean_check: restoration failed after the warm-up build" >&2
      return "$GATE_INFRA_STATUS"
    }
    return "$GATE_INFRA_STATUS"
  fi
  cargo lean-rust check || status=$?
  case "$status" in
    0|1) ;;
    *)
      printf 'lean_check: cargo lean-rust check exited unexpectedly (%s)\n' "$status" >&2
      status="$GATE_INFRA_STATUS"
      ;;
  esac
  if ! python3 "$repo/scripts/normalize_utf16_lean_generated.py"; then
    echo "lean_check: generated-file normalization failed" >&2
    gate_restore_csimp || {
      echo "lean_check: restoration failed after normalization" >&2
      return "$GATE_INFRA_STATUS"
    }
    return "$GATE_INFRA_STATUS"
  fi
  gate_restore_csimp || {
    echo "lean_check: final restoration failed" >&2
    return "$GATE_INFRA_STATUS"
  }
  return "$status"
)

strict_build() (
  cd "$verification" || {
    echo "strict_build: could not enter the verification directory" >&2
    return "$GATE_INFRA_STATUS"
  }
  if ! gate_move_csimp_aside; then
    echo "strict_build: could not guard Csimp.lean" >&2
    return "$GATE_INFRA_STATUS"
  fi
  local status=0
  LEAN_RUST_REQUIRE=proved cargo build --locked || status=$?
  case "$status" in
    0) ;;
    101) status=1 ;; # Cargo's documented build failure; still require the proof diagnostic.
    *)
      printf 'strict_build: cargo build exited unexpectedly (%s)\n' "$status" >&2
      status="$GATE_INFRA_STATUS"
      ;;
  esac
  gate_restore_csimp || {
    echo "strict_build: final restoration failed" >&2
    return "$GATE_INFRA_STATUS"
  }
  return "$status"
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

# Installs the production trap set: on any exit path (including INT and TERM,
# which are translated to exits) the guarded Csimp.lean is restored first,
# then the tracked sources. If any restoration fails, the recovery directory
# is kept on disk (so the only remaining copies are not deleted) and the
# script exits with a failing status. Defined as a function so that harness
# scenarios exercise exactly the trap setup the gate itself uses.
install_cleanup_traps() {
  trap 'exit 130' INT
  trap 'exit 143' TERM
  trap cleanup EXIT
}

# The gate itself only runs when the script is executed directly. Sourcing
# it (see scripts/test_utf16_gate_restore.sh) defines the variables and the
# helpers, creates the recovery snapshot, and stops before any scenario or
# trap installation.
cleanup() {
  local restore_failed=0
  gate_restore_csimp || restore_failed=1
  restore_files || restore_failed=1
  if [ "$restore_failed" -ne 0 ]; then
    printf 'formal gate: restoration failed; recovery data kept at %s\n' "$tmp" >&2
    exit 1
  fi
  rm -rf -- "$tmp"
}
# The gate itself only runs when the script is executed directly. Sourcing
# it (see scripts/test_utf16_gate_restore.sh) defines the variables and the
# helpers, creates the recovery snapshot, and stops before any scenario or
# trap installation.
if [[ "${BASH_SOURCE[0]}" != "$0" ]]; then
  return 0
fi

summary="$report_dir/formal-gate-negative-tests.txt"
{
  printf 'UTF-16 formal-gate negative tests\n'
  printf 'Started: %s\n' "$(date --iso-8601=seconds)"
  printf 'Branch: %s\n' "$(git -C "$repo" branch --show-current)"
  printf 'Command: bash scripts/check_utf16_formal_gate.sh\n\n'
} >"$summary"

install_cleanup_traps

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
mkdir -p "$stale_link_root/verification/utf16/src"
# Preserve every reviewed link so the control is valid for new proof domains.
for source_link in "$repo"/verification/utf16/src/*.rs; do
  [ -L "$source_link" ] || continue
  resolved="$(readlink -f "$source_link")"
  case "$resolved" in
    "$repo"/*) relative="${resolved#"$repo/"}" ;;
    *) echo "source link escapes repository: $source_link" >&2; exit 1 ;;
  esac
  mkdir -p "$stale_link_root/$(dirname "$relative")"
  cp -p -- "$resolved" "$stale_link_root/$relative"
  cp -P -- "$source_link" "$stale_link_root/verification/utf16/src/"
done
# Integration anchors are inspected directly, not through extracted links.
for anchor in \
  crates/teloxide-macros/src/bot_commands.rs \
  crates/teloxide-url/src/extract.rs \
  crates/teloxide-core/src/net/request.rs \
  crates/teloxide-storage/src/v2.rs \
  crates/teloxide-storage/src/sqlite_v2.rs
do
  mkdir -p "$stale_link_root/$(dirname "$anchor")"
  cp -p -- "$repo/$anchor" "$stale_link_root/$anchor"
done
run_success stale-production-source-link-control \
  python3 "$repo/scripts/check_utf16_source_link.py" "$stale_link_root"
printf 'fixture\n' >"$stale_link_root/crates/teloxide-core/src/types/message_entity.rs"
ln -snf ../../../crates/teloxide-core/src/types/message_entity.rs \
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

# The dialogue get_or_default obligation is linked to the production helper.
# This checks source freshness only; the changed tuple invalidates the
# extraction lock. The independent semantic rejection is tested separately.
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
restore_between_scenarios get-or-default-source-change

# LINK-INTEGRITY negative test (not semantic rejection): renaming the
# canonical independent definition must break the delegating refinement.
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
expect_failure get-or-default-spec-link-drift \
  'unknown (identifier|constant).*GetOrDefault\.freshPolicy' lean_check
restore_between_scenarios get-or-default-spec-link-drift

# SEMANTIC negative test: re-extract a well-typed but incorrect independent
# policy and require the actual refinement obligation to fail.
cp -p "$lock" "$tmp/baseline.lock"
python3 - "$dialogue_spec" <<'PY'
from pathlib import Path
import sys

path = Path(sys.argv[1])
text = path.read_text()
old = """def freshPolicy {α : Type} (fresh : α) : α × α :=
  (fresh, fresh)"""
if text.count(old) != 1:
    raise SystemExit("expected exactly one canonical freshPolicy definition")
text = text.replace(old, """class WrongSlot (α : Type) where
  twist : α → α

instance : WrongSlot Aeneas.Std.U64 where
  twist x := { bv := ~~~x.bv }

def freshPolicy {α : Type} [WrongSlot α] (fresh : α) : α × α :=
  (fresh, WrongSlot.twist fresh)""", 1)
old_thm = """@[utf16_audit]
theorem freshPolicy_stored_equals_returned {α : Type} (fresh : α) :
    freshPolicy fresh = (fresh, fresh) := rfl"""
if old_thm not in text:
    raise SystemExit("expected exactly one canonical pair-identity theorem")
path.write_text(text.replace(old_thm, """@[utf16_audit]
theorem freshPolicy_stored_equals_returned {α : Type} [WrongSlot α] (fresh : α) :
    freshPolicy fresh = (fresh, WrongSlot.twist fresh) := rfl""", 1))
PY
run_success get-or-default-semantic-drift-check lean_check
python3 - "$lock" "$tmp/baseline.lock" <<'PY'
import sys
import tomllib
from pathlib import Path

def states(path):
    data = tomllib.loads(Path(path).read_text())
    return {
        (model["rust"], obligation["label"], obligation["spec"]): obligation["status"]
        for model in data.get("model", [])
        for obligation in model.get("obligation", [])
    }

baseline = states(sys.argv[2])
current = states(sys.argv[1])
if set(baseline) != set(current):
    raise SystemExit("lock obligation identities drifted from the baseline")
expected = (
    "crate::model_fresh_policy_u64",
    "refines",
    "get_or_default_spec.freshPolicy",
)
failed = [key for key, status in baseline.items() if status == "proved" and current[key] != "proved"]
if failed != [expected] or current[expected] != "failed":
    raise SystemExit(f"unexpected semantic mutation result: failed={failed}, target={current.get(expected)!r}")
if any(status != "proved" for key, status in current.items() if key != expected):
    raise SystemExit("an unrelated obligation stopped being proved")
PY
expect_failure get-or-default-semantic-drift-strict-build \
  'not proved|failed' strict_build
restore_between_scenarios get-or-default-semantic-drift

# A change to the actual linked Rust policy must invalidate extracted evidence.
python3 - "$cache_policy" <<'PY_MUTANT'
from pathlib import Path
import sys

path = Path(sys.argv[1])
text = path.read_text()
old = "matches!(disposition, MutationDisposition::Applied | MutationDisposition::Indeterminate)"
if text.count(old) != 1:
    raise SystemExit("expected exactly one canonical invalidation expression")
path.write_text(text.replace(old, "matches!(disposition, MutationDisposition::Applied)", 1))
PY_MUTANT
expect_failure cache-invalidation-source-freshness \
  'source changed since.*extract|stale' lean_check
restore_between_scenarios cache-invalidation-source-freshness

# Change the independent truth table instead of refreshing the Rust lock:
# the same mismatch must fail refinement, not merely a source hash check.
cp -p "$lock" "$tmp/cache-baseline.lock"
python3 - "$cache_spec" <<'PY_MUTANT'
from pathlib import Path
import sys

path = Path(sys.argv[1])
text = path.read_text()
old = "  else if disposition = indeterminate then true\n"
if text.count(old) != 1:
    raise SystemExit("expected exactly one indeterminate truth-table branch")
path.write_text(text.replace(old, "", 1))
PY_MUTANT
run_success cache-invalidation-semantic-drift-check lean_check
python3 - "$lock" "$tmp/cache-baseline.lock" <<'PY_MUTANT'
from pathlib import Path
import sys
import tomllib

def states(path):
    data = tomllib.loads(Path(path).read_text())
    return {
        (model["rust"], obligation["label"], obligation["spec"]): obligation["status"]
        for model in data["model"]
        for obligation in model.get("obligation", [])
    }

current, baseline = map(states, sys.argv[1:])
target = ("crate::model_invalidates_cache", "refines", "cache_invalidation_spec.invalidates")
sibling = ("crate::model_drop_disposition", "refines", "cache_invalidation_spec.drop_disposition")
if current.keys() != baseline.keys() or any(baseline.get(key) != "proved" for key in (target, sibling)):
    raise SystemExit("cache mutation changed the obligation inventory or used an unproved baseline")
changed = {key: status for key, status in current.items() if status != baseline[key]}
# Both proofs elaborate in Proofs.CacheInvalidation. If the mutated theorem
# breaks the module, Lean Rust can mark its sibling failed too. This is not
# evidence of a drop-disposition counterexample. Every obligation outside
# that proof unit must keep its status; the restored gate must prove both.
if changed not in ({target: "failed"}, {target: "failed", sibling: "failed"}):
    raise SystemExit(f"unexpected CacheMe refinement mutation result: {changed}")
print(f"CacheMe refinement mutation rejected: {changed}")
PY_MUTANT
expect_failure cache-invalidation-semantic-drift-strict-build \
  'not proved|failed' strict_build
restore_between_scenarios cache-invalidation-semantic-drift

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
cmp -s "$production_dialogue" "$tmp/get_or_default.rs"
cmp -s "$dialogue_spec" "$tmp/Spec.GetOrDefault.lean"
cmp -s "$cache_policy" "$tmp/cache_policy.rs"
cmp -s "$cache_spec" "$tmp/Spec.CacheInvalidation.lean"
printf 'Finished: %s\n' "$(date --iso-8601=seconds)" >>"$summary"
printf 'PASS: all negative scenarios rejected; all source and lock files restored\n' |
  tee -a "$summary"
rm -rf -- "$tmp"
trap - EXIT
