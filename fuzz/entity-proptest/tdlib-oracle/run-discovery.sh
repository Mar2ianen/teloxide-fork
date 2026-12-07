#!/usr/bin/env bash
# One-shot Actions helper: only generated inputs; no live Telegram access.
set -euo pipefail

[[ $# -ge 5 ]] || { echo "usage: $0 RUNNER OUTPUT SECONDS CASE_CAP SEED..." >&2; exit 2; }
runner=$1 out=$2 seconds=$3 cap=$4
shift 4
[[ "$runner" = /* && -x "$runner" && "$out" = /* ]]
[[ "$seconds" =~ ^[1-9][0-9]{0,3}$ && "$cap" =~ ^[1-9][0-9]*$ ]]
mkdir -p "$out"
pids=()
for seed in "$@"; do
    [[ "$seed" =~ ^[1-9][0-9]{0,8}$ ]]
    mkdir "$out/seed-$seed"
    MARKDOWN_RUN_DIR="$out/seed-$seed" MARKDOWN_SEED="$seed" MARKDOWN_FOCUSED="$((seed % 2))" \
      MARKDOWN_SECONDS="$seconds" MARKDOWN_MAX_CASES="$cap" \
      timeout --kill-after=5s "$((seconds + 30))s" "$runner" \
      --ignored --exact discover_markdown --nocapture >"$out/seed-$seed/log" 2>&1 &
    pids+=("$!")
done

report() {
    for f in "$out"/seed-*/status; do
        [[ ! -f "$f" ]] || cat "$f"
    done
}
printf 'Started %s discovery workers at %s\n' "${#pids[@]}" "$(date -u +%FT%TZ)"

rc=0
for pid in "${pids[@]}"; do wait "$pid" || rc=1; done
report
if (( rc )); then
    for f in "$out"/seed-*/log; do tail -20 "$f" >&2; done
fi
printf '%s %s\n' "$rc" "$(date -u +%FT%TZ)" >"$out/completed"
exit "$rc"
