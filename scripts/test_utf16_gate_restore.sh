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
sandboxes=()

cleanup_sandboxes() {
  for dir in "${sandboxes[@]:-}"; do
    [ -n "$dir" ] && [ -d "$dir" ] && chmod -R u+w "$dir" 2>/dev/null
    rm -rf -- "${dir:-/nonexistent}"
  done
}
trap cleanup_sandboxes EXIT

new_sandbox() {
  local dir
  dir="$(mktemp -d)"
  sandboxes+=("$dir")
  git -C "$dir" init -q
  mkdir -p "$dir/crates/teloxide-core/lean/Proofs" \
    "$dir/crates/teloxide-core/lean/Spec" \
    "$dir/crates/teloxide-core/src/types" \
    "$dir/verification/utf16/lean/LeanRustGen"
  printf 'proof v1\n' >"$dir/crates/teloxide-core/lean/Proofs/Utf16.lean"
  printf 'spec v1\n' >"$dir/crates/teloxide-core/lean/Spec/Utf16.lean"
  printf 'lock v1\n' >"$dir/verification/utf16/lean-rust.lock"
  printf 'production v1\n' >"$dir/crates/teloxide-core/src/types/utf16_offset.rs"
  printf 'message v1\n' >"$dir/crates/teloxide-core/src/types/message_policy.rs"
  printf 'update v1\n' >"$dir/crates/teloxide-core/src/types/update_policy.rs"
  # The generated, untracked Csimp.lean the gate guards.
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

restore_files || { echo "restore_files failed on the normal path" >&2; exit 1; }

cmp -s "\$proof" "\$tmp/Utf16.lean" || { echo "proof mismatch" >&2; exit 1; }
cmp -s "\$spec" "\$tmp/Spec.Utf16.lean" || { echo "spec mismatch" >&2; exit 1; }
cmp -s "\$lock" "\$tmp/lean-rust.lock" || { echo "lock mismatch" >&2; exit 1; }
cmp -s "\$production" "\$tmp/utf16_offset.rs" || { echo "production mismatch" >&2; exit 1; }
cmp -s "\$message_policy" "\$tmp/message_policy.rs" || { echo "message policy mismatch" >&2; exit 1; }
cmp -s "\$update_policy" "\$tmp/update_policy.rs" || { echo "update policy mismatch" >&2; exit 1; }

(cleanup) || { echo "cleanup failed on the normal path" >&2; exit 1; }
[ ! -d "\$tmp" ] || { echo "recovery directory kept after a successful cleanup" >&2; exit 1; }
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
  if [ "$(id -u)" -eq 0 ]; then
    printf 'SKIP: C2 (running as root; directory permissions do not apply)\n'
    return 0
  fi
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

# I: an interrupted gate still restores everything through the EXIT trap:
# tracked sources byte-for-byte, the generated Csimp.lean back in place, and
# the recovery directory removed after a successful restoration.
scenario_i_interruption() {
  local dir
  dir="$(new_sandbox)"
  cd "$dir"
  setsid bash -c '
    set -uo pipefail
    source "'"$gate_script"'"
    trap cleanup EXIT
    printf "proof dirt\n" > "$proof"
    printf "spec dirt\n" > "$spec"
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
  cmp -s "$dir/crates/teloxide-core/lean/Proofs/Utf16.lean" \
    <(printf 'proof v1\n') || { echo "proof not restored after interruption" >&2; return 1; }
  cmp -s "$dir/crates/teloxide-core/lean/Spec/Utf16.lean" \
    <(printf 'spec v1\n') || { echo "spec not restored after interruption" >&2; return 1; }
  [ -e "$dir/verification/utf16/lean/LeanRustGen/Csimp.lean" ] || {
    echo "generated Csimp.lean not restored after interruption" >&2
    return 1
  }
  local tmp_dir
  tmp_dir="$(find "$dir/target/utf16-formal-gate" -maxdepth 1 -name 'mutation.*' -print -quit)"
  [ -z "$tmp_dir" ] || { echo "recovery directory kept after a successful restoration" >&2; return 1; }
}

printf 'UTF-16 formal-gate restore/cleanup harness tests\n\n'

check "R1: early restoration failure is not masked and cleanup fails closed" \
  scenario_r1_masked_early_failure
check "R3: normal restoration verifies byte-for-byte and cleanup removes recovery" \
  scenario_r3_normal_restoration
check "C1: generated Csimp.lean restoration is verified before the recovery copy is removed" \
  scenario_c1_csimp_restore_verified
check "C2: failed generated Csimp.lean restoration retains the recovery copy" \
  scenario_c2_csimp_restore_failure_retains_recovery
check "I: interrupted gate restores everything through the EXIT trap" \
  scenario_i_interruption

printf '\n%d passed, %d failed\n' "$passed" "$failed"
[ "$failed" -eq 0 ]
