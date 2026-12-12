#!/usr/bin/env bash
# Candidate inventory, not a semantic lint. Matches include safe usages and
# can miss aliases, macro expansions, multiline paths and indirect calls.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

scan() {
    local label=$1 pattern=$2 status=0
    printf '\n=== %s ===\n' "$label"
    git grep -n -E "$pattern" -- ':(glob)crates/**/*.rs' || status=$?
    case "$status" in
        0) ;;
        1) printf 'No textual candidates found (not a proof of absence).\n' ;;
        *) return "$status" ;;
    esac
}

scan 'Blocking in async: inspect execution context and offloading' \
    '(std::(thread::sleep|fs::|io::|process::Command|net::)|[.]blocking_(lock|read|write|send|recv)[[:space:]]*[(]|[.]block_on[[:space:]]*[(]|block_in_place[[:space:]]*[(])'
scan 'Lock order: inspect nested acquisitions, guard lifetimes and callees' \
    '[.](lock|read|write|try_lock|try_read|try_write|lock_owned|read_owned|write_owned)[[:space:]]*[(]'
scan 'Spawn pressure and task ownership: inspect admission, handles and shutdown' \
    '((tokio::(task::)?|task::)?spawn(_local|_blocking)?[[:space:]]*[(]|[.]spawn(_local|_blocking|_on)?[[:space:]]*[(]|JoinSet|JoinHandle|AbortHandle)'
scan 'Cancellation: inspect select branches, ownership and restart semantics' \
    '(select!|[.](read_exact|read_to_end|read_to_string|write_all|reserve|reserve_owned|acquire|acquire_owned)[[:space:]]*[(])'
scan 'Queue growth: inspect producer bounds, consumer progress and memory budget' \
    '(unbounded_channel|Unbounded(Sender|Receiver)|channel::unbounded|mpsc::unbounded|VecDeque|FuturesUnordered)'
