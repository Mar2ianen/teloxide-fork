#!/usr/bin/env bash
# Harness-only failure-injection tests for the restore/cleanup machinery of
# scripts/check_utf16_formal_gate.sh.
#
# The gate script is sourced inside a throwaway sandbox git repository, so
# every path it computes is sandbox-local and no Lean or cargo build runs.
# These tests exercise exactly what the 32 semantic negative scenarios do
# not: early restoration failures, cleanup behaviour on failure, the
# generated Csimp.lean recovery contract, and signal interruption.
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
gate_script="$script_dir/check_utf16_formal_gate.sh"

passed=0
failed=0
skipped=0

# Sandboxes live under a single parent-owned root, registered here in the
# parent shell: `new_sandbox` used to be called from a command substitution,
# so every directory it registered in the parent's array was silently
# dropped by the subshell and leaked. One root, one EXIT trap.
sandbox_root=""
cleanup_sandboxes() {
  if [ -n "$sandbox_root" ] && [ -d "$sandbox_root" ]; then
    chmod -R u+w "$sandbox_root" 2>/dev/null || true
    rm -rf -- "$sandbox_root"
  fi
}
trap cleanup_sandboxes EXIT
sandbox_root="$(mktemp -d "${TMPDIR:-/tmp}/utf16-gate-harness.XXXXXX")"

# One fixture per file the gate snapshots. The count check in `new_sandbox`
# keeps this list synchronized with the production recovery set.
fixture_files=(
  "crates/teloxide-core/lean/Proofs/Utf16.lean"
  "crates/teloxide-core/lean/Spec/Utf16.lean"
  "verification/utf16/lean-rust.lock"
  "crates/teloxide-core/src/types/utf16_offset.rs"
  "crates/teloxide-core/src/types/message_policy.rs"
  "crates/teloxide-core/src/types/update_policy.rs"
  "crates/teloxide/src/dispatching/dialogue/get_or_default.rs"
  "crates/teloxide-core/lean/Spec/GetOrDefault.lean"
  "crates/teloxide-core/src/adaptors/cache_me/policy.rs"
  "crates/teloxide-core/lean/Spec/CacheInvalidation.lean"
)

new_sandbox() {
  local dir
  dir="$(mktemp -d "$sandbox_root/sandbox.XXXXXX")"
  git -C "$dir" init -q
  local rel
  for rel in "${fixture_files[@]}"; do
    mkdir -p "$dir/$(dirname "$rel")"
    printf 'fixture %s\n' "$rel" >"$dir/$rel"
  done
  local snapshot_sources
  snapshot_sources="$(sed -n '1,/^restore_files()/p' "$gate_script" |
    grep -c '^cp -p "\$[a-z_]*" "\$tmp/')"
  if [ "$snapshot_sources" -ne "${#fixture_files[@]}" ]; then
    printf 'fixture drift: gate snapshots %s files but harness creates %s\n' \
      "$snapshot_sources" "${#fixture_files[@]}" >&2
    exit 1
  fi
  # The generated, untracked Csimp.lean the gate guards.
  mkdir -p "$dir/verification/utf16/lean/LeanRustGen"
  printf 'generated csimp\n' >"$dir/verification/utf16/lean/LeanRustGen/Csimp.lean"
  printf '%s' "$dir"
}

check() {
  local name="$1"
  shift
  if "$@"; then
    printf 'PASS: %s\n' "$name"
    passed=$((passed + 1))
  else
    printf 'FAIL: %s\n' "$name" >&2
    failed=$((failed + 1))
  fi
}

skip() {
  printf 'SKIP: %s\n' "$1"
  skipped=$((skipped + 1))
}

# R1: an early restoration failure must not be masked by later successful
# commands: restore_files returns nonzero, the remaining tracked files are
# still restored, and cleanup keeps the recovery directory and fails.
scenario_r1_masked_early_failure() {
  local dir
  dir="$(new_sandbox)"
  cd "$dir"
  bash -s <<EOF || return 1
set -uo pipefail
source "$gate_script"

printf 'proof dirt\n' > "\$proof"
printf 'lock dirt\n' > "\$lock"
rm "\$tmp/Utf16.lean"

if restore_files; then
  echo "restore_files returned 0 despite the missing snapshot" >&2
  exit 1
fi

# The other tracked files must still be restored and verified.
cmp -s "\$spec" "\$tmp/Spec.Utf16.lean" || { echo "spec not restored" >&2; exit 1; }
cmp -s "\$lock" "\$tmp/lean-rust.lock" || { echo "lock not restored" >&2; exit 1; }

# cleanup must fail closed and keep the recovery directory.
if (cleanup); then
  echo "cleanup returned 0 despite the failed restoration" >&2
  exit 1
fi
[ -d "\$tmp" ] || { echo "recovery directory was deleted on failure" >&2; exit 1; }
EOF
}

# R2: a failed cp must remain a failure even when the target already matches
# its snapshot and the final cmp would succeed. Exercise both dialogue files
# and prove cleanup retains the snapshots until a later verified restoration.
scenario_r2_dialogue_restore_failures_accumulate() {
  local dir
  dir="$(new_sandbox)"
  cd "$dir"
  bash -s <<EOF || return 1
set -uo pipefail
source "$gate_script"

mkdir -p "\$tmp/bin"
export REAL_CP="\$(command -v cp)"
cat >"\$tmp/bin/cp" <<'SHIM'
#!/usr/bin/env bash
if [[ "\${1:-}" == -p && "\${2:-}" == "\$FAIL_SOURCE" && "\${3:-}" == "\$FAIL_TARGET" ]]; then
  exit 73
fi
exec "\$REAL_CP" "\$@"
SHIM
chmod +x "\$tmp/bin/cp"
export PATH="\$tmp/bin:\$PATH"

# The failed cp leaves an already-correct target unchanged, so every cmp
# succeeds. restore_files must still report the failed restoration.
export FAIL_SOURCE="\$tmp/get_or_default.rs"
export FAIL_TARGET="\$production_dialogue"
if restore_files; then
  echo "restore_files masked a failed get_or_default.rs copy" >&2
  exit 1
fi
cmp -s "\$production_dialogue" "\$tmp/get_or_default.rs" || {
  echo "get_or_default.rs target should still match its snapshot" >&2
  exit 1
}
if (cleanup); then
  echo "cleanup accepted the failed get_or_default.rs copy" >&2
  exit 1
fi
[ -d "\$tmp" ] || { echo "cleanup deleted snapshots after failed dialogue restore" >&2; exit 1; }

export FAIL_SOURCE="\$tmp/Spec.GetOrDefault.lean"
export FAIL_TARGET="\$dialogue_spec"
if restore_files; then
  echo "restore_files masked a failed Spec/GetOrDefault.lean copy" >&2
  exit 1
fi
cmp -s "\$dialogue_spec" "\$tmp/Spec.GetOrDefault.lean" || {
  echo "GetOrDefault spec target should still match its snapshot" >&2
  exit 1
}
if (cleanup); then
  echo "cleanup accepted the failed GetOrDefault spec copy" >&2
  exit 1
fi
[ -d "\$tmp" ] || { echo "cleanup deleted snapshots after failed spec restore" >&2; exit 1; }

unset FAIL_SOURCE FAIL_TARGET
(cleanup) || { echo "cleanup failed after injection was disabled" >&2; exit 1; }
[ ! -d "\$tmp" ] || { echo "recovery directory kept after verified cleanup" >&2; exit 1; }
cmp -s "\$production_dialogue" <(printf 'fixture crates/teloxide/src/dispatching/dialogue/get_or_default.rs\n') || {
  echo "dialogue production source changed after injected cleanup" >&2
  exit 1
}
cmp -s "\$dialogue_spec" <(printf 'fixture crates/teloxide-core/lean/Spec/GetOrDefault.lean\n') || {
  echo "dialogue spec changed after injected cleanup" >&2
  exit 1
}
EOF
}

# R3: a normal restoration restores every tracked file byte-for-byte and a
# successful cleanup removes the recovery directory.
scenario_r3_normal_restoration() {
  local dir
  dir="$(new_sandbox)"
  cd "$dir"
  bash -s <<EOF || return 1
set -uo pipefail
source "$gate_script"

printf 'dirt\n' > "\$proof"
printf 'dirt\n' > "\$spec"
printf 'dirt\n' > "\$lock"
printf 'dirt\n' > "\$production"
printf 'dirt\n' > "\$message_policy"
printf 'dirt\n' > "\$update_policy"
printf 'dirt\n' > "\$production_dialogue"
printf 'dirt\n' > "\$dialogue_spec"
printf 'dirt\n' > "\$cache_policy"
printf 'dirt\n' > "\$cache_spec"

restore_between_scenarios "harness normal-restoration scenario"

cmp -s "\$proof" "\$tmp/Utf16.lean" || { echo "proof mismatch" >&2; exit 1; }
cmp -s "\$spec" "\$tmp/Spec.Utf16.lean" || { echo "spec mismatch" >&2; exit 1; }
cmp -s "\$lock" "\$tmp/lean-rust.lock" || { echo "lock mismatch" >&2; exit 1; }
cmp -s "\$production" "\$tmp/utf16_offset.rs" || { echo "production mismatch" >&2; exit 1; }
cmp -s "\$message_policy" "\$tmp/message_policy.rs" || { echo "message policy mismatch" >&2; exit 1; }
cmp -s "\$update_policy" "\$tmp/update_policy.rs" || { echo "update policy mismatch" >&2; exit 1; }
cmp -s "\$production_dialogue" "\$tmp/get_or_default.rs" || { echo "dialogue production mismatch" >&2; exit 1; }
cmp -s "\$dialogue_spec" "\$tmp/Spec.GetOrDefault.lean" || { echo "dialogue spec mismatch" >&2; exit 1; }
cmp -s "\$cache_policy" "\$tmp/cache_policy.rs" || { echo "cache policy mismatch" >&2; exit 1; }
cmp -s "\$cache_spec" "\$tmp/Spec.CacheInvalidation.lean" || { echo "cache spec mismatch" >&2; exit 1; }

(cleanup) || { echo "cleanup failed on the normal path" >&2; exit 1; }
[ ! -d "\$tmp" ] || { echo "recovery directory kept after a successful cleanup" >&2; exit 1; }
cmp -s "\$production_dialogue" <(printf 'fixture crates/teloxide/src/dispatching/dialogue/get_or_default.rs\n') || {
  echo "dialogue production source changed after cleanup" >&2
  exit 1
}
cmp -s "\$dialogue_spec" <(printf 'fixture crates/teloxide-core/lean/Spec/GetOrDefault.lean\n') || {
  echo "dialogue spec changed after cleanup" >&2
  exit 1
}
EOF
}

# C1: restoring the generated Csimp.lean verifies the copy byte-for-byte and
# only then removes the recovery copy.
scenario_c1_csimp_restore_verified() {
  local dir
  dir="$(new_sandbox)"
  cd "$dir"
  bash -s <<EOF || return 1
set -uo pipefail
source "$gate_script"

target="\$verification/lean/LeanRustGen/Csimp.lean"

gate_move_csimp_aside || { echo "could not move Csimp.lean aside" >&2; exit 1; }
[ ! -e "\$target" ] || { echo "target still present after the move" >&2; exit 1; }
[ -e "\$tmp/guarded-Csimp.lean" ] || { echo "recovery copy missing" >&2; exit 1; }

gate_restore_csimp || { echo "gate_restore_csimp failed" >&2; exit 1; }
[ -e "\$target" ] || { echo "target not restored" >&2; exit 1; }
printf 'generated csimp\n' | cmp -s "\$target" - || { echo "target content mismatch" >&2; exit 1; }
[ ! -e "\$tmp/guarded-Csimp.lean" ] || { echo "recovery copy kept after a verified restoration" >&2; exit 1; }
EOF
}

# C2: a failed restoration of the generated Csimp.lean retains the recovery
# copy (it is never lost before the target is verified). Requires the ability
# to make a directory unwritable, so it is skipped for root.
scenario_c2_csimp_restore_failure_retains_recovery() {
  local dir
  dir="$(new_sandbox)"
  cd "$dir"
  bash -s <<EOF || return 1
set -uo pipefail
source "$gate_script"

target_dir="\$verification/lean/LeanRustGen"
target="\$target_dir/Csimp.lean"

gate_move_csimp_aside || { echo "could not move Csimp.lean aside" >&2; exit 1; }

chmod 555 "\$target_dir"
if gate_restore_csimp; then
  chmod 755 "\$target_dir"
  echo "gate_restore_csimp succeeded despite the unwritable directory" >&2
  exit 1
fi
chmod 755 "\$target_dir"

[ -e "\$tmp/guarded-Csimp.lean" ] || { echo "recovery copy was lost on failure" >&2; exit 1; }
EOF
}

# I: an interrupted gate still restores everything through the production
# trap set (`install_cleanup_traps`, the same function the gate's execution
# section uses): tracked sources byte-for-byte, the generated Csimp.lean back
# in place byte-for-byte, and the recovery directory removed after a
# successful restoration.
scenario_i_interruption() {
  local dir
  dir="$(new_sandbox)"
  cd "$dir"
  setsid bash -c '
    set -uo pipefail
    source "'"$gate_script"'"
    install_cleanup_traps
    printf "proof dirt\n" > "$proof"
    printf "spec dirt\n" > "$spec"
    printf "dialogue production dirt\n" > "$production_dialogue"
    printf "dialogue spec dirt\n" > "$dialogue_spec"
    gate_move_csimp_aside || exit 1
    sleep 30
  ' &
  local pid=$!
  # Wait until the child has moved Csimp.lean aside (it is gone from the
  # tree), then interrupt the whole process group.
  local moved=0
  for _ in $(seq 1 200); do
    if [ ! -e "$dir/verification/utf16/lean/LeanRustGen/Csimp.lean" ]; then
      moved=1
      break
    fi
    sleep 0.05
  done
  [ "$moved" -eq 1 ] || { kill -TERM -- -"$pid" 2>/dev/null; wait "$pid" 2>/dev/null; return 1; }
  kill -TERM -- -"$pid" 2>/dev/null || true
  set +e
  wait "$pid"
  local rc=$?
  set -e
  [ "$rc" -eq 143 ] || { echo "interrupted gate exited with $rc, expected 143" >&2; return 1; }
  local rel
  for rel in "${fixture_files[@]}"; do
    cmp -s "$dir/$rel" <(printf 'fixture %s\n' "$rel") || {
      echo "$rel not restored byte-for-byte after interruption" >&2
      return 1
    }
  done
  cmp -s "$dir/verification/utf16/lean/LeanRustGen/Csimp.lean" \
    <(printf 'generated csimp\n') || {
    echo "generated Csimp.lean not restored byte-for-byte after interruption" >&2
    return 1
  }
  local tmp_dir
  tmp_dir="$(find "$dir/target/utf16-formal-gate" -maxdepth 1 -name 'mutation.*' -print -quit)"
  [ -z "$tmp_dir" ] || { echo "recovery directory kept after a successful restoration" >&2; return 1; }
}

# F: the fail-closed contract of the semantic/infrastructure boundary.
#
# A proof check that is rejected semantically must exit 1 when the
# environment around it is intact, but the very same rejection must be
# reported with the dedicated infrastructure status 3 as soon as the
# restoration of the guarded file breaks: expect_failure-style callers may
# only treat exit 1 as the expected rejection, and an infra failure must
# terminate the sequence instead of passing the scenario on a corrupted
# tree. The guard must then refuse a second move while the recovery copy is
# still in place, whatever the tree now contains.
scenario_f_infra_status_dominates_semantic_rejection() {
  local dir
  dir="$(new_sandbox)"
  cd "$dir"
  bash -s <<EOF || return 1
set -uo pipefail
source "$gate_script"

# A trivial normalizer so that lean_check reaches its final restoration.
mkdir -p "\$repo/scripts"
printf '#!/usr/bin/env python3\n' >"\$repo/scripts/normalize_utf16_lean_generated.py"

target_dir="\$verification/lean/LeanRustGen"
target="\$target_dir/Csimp.lean"

# A cargo shim: the warm-up build succeeds; the proof check is
# rejected semantically and -- when the break flag exists -- makes the
# restoration of the guarded file impossible before exiting, simulating an
# environment failure between the guard and the final restoration.
mkdir -p "\$tmp/bin"
cat >"\$tmp/bin/cargo" <<'SHIM'
#!/usr/bin/env bash
if [ "\${1:-}" = "lean-rust" ]; then
  if [ -e "\$BREAK_FLAG" ]; then
    chmod 555 "\$TARGET_DIR"
  fi
elif [ "\${LEAN_RUST_REQUIRE:-}" != proved ]; then
  exit 0
fi
echo "proof rejected: sorryAx" >&2
if [ "\${COMMAND_STATUS:-1}" = signal ]; then
  kill -TERM "\$\$"
fi
exit "\${COMMAND_STATUS:-1}"
SHIM
chmod +x "\$tmp/bin/cargo"
export PATH="\$tmp/bin:\$PATH"
export TARGET_DIR="\$target_dir"
break_flag="\$tmp/break-restore"
rm -f "\$break_flag"
export BREAK_FLAG="\$break_flag"

# Phase 1: the semantic rejection with an intact environment exits 1.
rc=0
lean_check || rc=\$?
[ "\$rc" -eq 1 ] || { echo "lean_check exited \$rc, expected the semantic status 1" >&2; exit 1; }
if [ -e "\$tmp/guarded-Csimp.lean" ]; then
  echo "recovery copy survived a successful restoration" >&2
  exit 1
fi

# Abnormal Cargo statuses cannot satisfy expect_failure even when Cargo
# has already printed the expected diagnostic. Also exercise the actual
# strict-build rejection code (101), not just the check subcommand's 1.
summary="\$report_dir/test-summary"
: >"\$summary"
(
  export COMMAND_STATUS=101
  expect_failure strict-rejected 'sorryAx' strict_build
)
for gate in lean_check strict_build; do
  for abnormal in 2 126 127 signal; do
    rc=0
    (
      export COMMAND_STATUS="\$abnormal"
      expect_failure "abnormal-\$gate-\$abnormal" 'sorryAx' "\$gate"
    ) || rc=\$?
    [ "\$rc" -eq 3 ] || {
      echo "\$gate accepted or misclassified abnormal status \$abnormal: \$rc" >&2
      exit 1
    }
    cmp -s "\$target" <(printf 'generated csimp\n') || exit 1
  done
done
rc=0
(expect_failure abnormal-direct 'sorryAx' bash -c 'echo sorryAx; exit 2') || rc=\$?
[ "\$rc" -eq 3 ] || exit 1
[ "\$(wc -l <"\$summary")" -eq 1 ] || exit 1

# Phase 2: the same semantic rejection with broken restoration must surface
# as infrastructure status 3, never as a passable semantic failure.
printf 'generated csimp\n' >"\$target"
touch "\$break_flag"
rc=0
lean_check || rc=\$?
chmod 755 "\$target_dir"
rm -f "\$break_flag"
[ "\$rc" -eq 3 ] || { echo "lean_check exited \$rc, expected infrastructure status 3" >&2; exit 1; }

# The original recovery copy survived the failed restoration.
[ -e "\$tmp/guarded-Csimp.lean" ] || { echo "recovery copy was lost" >&2; exit 1; }
printf 'generated csimp\n' | cmp -s "\$tmp/guarded-Csimp.lean" - || {
  echo "recovery copy was corrupted" >&2
  exit 1
}

# Phase 3: a subsequent guard attempt refuses while the recovery copy is
# alive, even though a fresh generated file has appeared in the tree.
printf 'fresh generated csimp\n' >"\$target"
if gate_move_csimp_aside; then
  echo "the guard did not refuse while a recovery copy exists" >&2
  exit 1
fi
[ -e "\$target" ] || { echo "the fresh generated file was moved despite the refusal" >&2; exit 1; }
printf 'generated csimp\n' | cmp -s "\$tmp/guarded-Csimp.lean" - || {
  echo "the recovery copy was overwritten by the second guard" >&2
  exit 1
}
EOF
}

printf 'UTF-16 formal-gate restore/cleanup harness tests\n\n'

check "R1: early restoration failure is not masked and cleanup fails closed" \
  scenario_r1_masked_early_failure
check "R2: dialogue restoration failures are accumulated even when final comparisons match" \
  scenario_r2_dialogue_restore_failures_accumulate
check "R3: normal restoration verifies byte-for-byte and cleanup removes recovery" \
  scenario_r3_normal_restoration
check "C1: generated Csimp.lean restoration is verified before the recovery copy is removed" \
  scenario_c1_csimp_restore_verified
if [ "$(id -u)" -eq 0 ]; then
  skip "C2: failed generated Csimp.lean restoration retains the recovery copy (running as root; directory permissions do not apply)"
else
  check "C2: failed generated Csimp.lean restoration retains the recovery copy" \
    scenario_c2_csimp_restore_failure_retains_recovery
fi
check "F: broken restoration upgrades a semantic rejection to infrastructure status and the guard refuses a second move" \
  scenario_f_infra_status_dominates_semantic_rejection
check "I: interrupted gate restores everything through the production trap set" \
  scenario_i_interruption

printf '\n%d passed, %d failed, %d skipped\n' "$passed" "$failed" "$skipped"
[ "$failed" -eq 0 ]
