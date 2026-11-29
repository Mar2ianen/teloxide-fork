#!/usr/bin/env bash
set -euo pipefail

repo="$(git rev-parse --show-toplevel)"
runs="${UTF16_BENCH_RUNS:-15}"
cpu="${UTF16_BENCH_CPU:-2}"

if [[ "$#" -gt 1 ]]; then
  echo "usage: $0 [output-directory]" >&2
  exit 2
fi
if [[ ! "$runs" =~ ^[1-9][0-9]*$ ]]; then
  echo "UTF16_BENCH_RUNS must be a positive integer" >&2
  exit 2
fi

if [[ "$#" -eq 1 ]]; then
  output_dir="$1"
  if [[ "$output_dir" != /* ]]; then
    output_dir="$repo/$output_dir"
  fi
else
  output_dir="$repo/target/utf16-benchmark/$(date -u +%Y%m%dT%H%M%SZ)-$$"
fi
if [[ -e "$output_dir" ]]; then
  echo "benchmark output directory already exists: $output_dir" >&2
  exit 2
fi

mkdir -p "$repo/target/tmp" "$output_dir/raw"
export TMPDIR="$repo/target/tmp"

artifact_json="$output_dir/cargo-artifacts.jsonl"
(
  cd "$repo"
  cargo +stable bench --locked --no-run --message-format=json \
    -p teloxide-core --features full --bench utf16_entity_parse
) >"$artifact_json"

binary="$(
  python3 - "$artifact_json" <<'PY'
import json
import sys

matches = []
with open(sys.argv[1], encoding="utf-8") as artifacts:
    for line in artifacts:
        try:
            item = json.loads(line)
        except json.JSONDecodeError:
            continue
        target = item.get("target", {})
        executable = item.get("executable")
        if (
            item.get("reason") == "compiler-artifact"
            and target.get("name") == "utf16_entity_parse"
            and executable
        ):
            matches.append(executable)

if len(matches) != 1:
    raise SystemExit(f"expected one Cargo artifact, found {matches!r}")
print(matches[0])
PY
)"

if [[ ! -x "$binary" ]]; then
  echo "Cargo reported a missing or non-executable benchmark binary: $binary" >&2
  exit 1
fi
binary_relative="${binary#"$repo"/}"

if command -v taskset >/dev/null 2>&1; then
  affinity="CPU $cpu"
else
  affinity="unpinned (taskset is unavailable)"
fi
worktree_dirty=false
if [[ -n "$(git -C "$repo" status --porcelain --untracked-files=all)" ]]; then
  worktree_dirty=true
fi
cpu_model="unavailable"
if [[ -r /proc/cpuinfo ]]; then
  cpu_model="$(awk -F: '/model name/ { gsub(/^[ \t]+/, "", $2); print $2; exit }' /proc/cpuinfo)"
fi

for run in $(seq 1 "$runs"); do
  raw_csv="$output_dir/raw/run-$(printf '%03d' "$run").csv"
  if command -v taskset >/dev/null 2>&1; then
    taskset -c "$cpu" "$binary" >"$raw_csv"
  else
    "$binary" >"$raw_csv"
  fi
done

python3 - "$output_dir" "$runs" <<'PY'
import csv
import sys
from pathlib import Path

output_dir = Path(sys.argv[1])
runs = int(sys.argv[2])
expected_header = [
    "workload",
    "scalars",
    "entities",
    "current_ns",
    "legacy_ns",
    "ratio",
]

with (output_dir / "results.csv").open("w", newline="", encoding="utf-8") as result_file:
    writer = csv.writer(result_file, lineterminator="\n")
    writer.writerow(["process_run", *expected_header])
    for run in range(1, runs + 1):
        raw_path = output_dir / "raw" / f"run-{run:03}.csv"
        with raw_path.open(newline="", encoding="utf-8") as raw_file:
            rows = list(csv.reader(raw_file))
        if not rows or rows[0] != expected_header:
            raise SystemExit(f"unexpected CSV header in {raw_path}")
        for row in rows[1:]:
            if len(row) != len(expected_header):
                raise SystemExit(f"malformed CSV row in {raw_path}: {row!r}")
            writer.writerow([run, *row])
PY

{
  printf 'date_utc=%s\n' "$(date -u --iso-8601=seconds)"
  printf 'commit=%s\n' "$(git -C "$repo" rev-parse HEAD)"
  printf 'branch=%s\n' "$(git -C "$repo" branch --show-current)"
  printf 'worktree_dirty=%s\n' "$worktree_dirty"
  printf 'rustc=%s\n' "$(rustc +stable --version)"
  printf 'cargo=%s\n' "$(cargo +stable --version)"
  printf 'uname=%s\n' "$(uname -a)"
  printf 'cpu_model=%s\n' "$cpu_model"
  printf 'benchmark_binary=%s\n' "$binary_relative"
  printf 'benchmark_sha256=%s\n' "$(sha256sum "$binary" | cut -d' ' -f1)"
  printf 'benchmark_source_sha256=%s\n' \
    "$(sha256sum "$repo/crates/teloxide-core/benches/utf16_entity_parse.rs" | cut -d' ' -f1)"
  printf 'parser_source_sha256=%s\n' \
    "$(sha256sum "$repo/crates/teloxide-core/src/types/message_entity.rs" | cut -d' ' -f1)"
  printf 'offset_helper_source_sha256=%s\n' \
    "$(sha256sum "$repo/crates/teloxide-core/src/types/utf16_offset.rs" | cut -d' ' -f1)"
  printf 'process_runs=%s\n' "$runs"
  printf 'samples_per_process=9\nparses_per_sample=50000\n'
  printf 'cpu_affinity=%s\n' "$affinity"
  printf 'cpu_request=%s\n' "$cpu"
} >"$output_dir/metadata.txt"

printf 'Raw process CSVs: %s/raw/\nCombined CSV: %s/results.csv\nMetadata: %s/metadata.txt\n' \
  "$output_dir" "$output_dir" "$output_dir"
