#!/usr/bin/env bash
set -euo pipefail

repo="$(git rev-parse --show-toplevel)"
runs="${UTF16_BENCH_RUNS:-15}"
cpu="${UTF16_BENCH_CPU:-2}"

if [[ "$#" -gt 1 ]]; then
  echo "usage: $0 [output-directory]" >&2
  exit 2
fi
if [[ ! "$runs" =~ ^[1-9][0-9]*$ || "$runs" -lt 15 ]]; then
  echo "UTF16_BENCH_RUNS must be an integer >= 15" >&2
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
    -p teloxide-core --features full --benches
) >"$artifact_json"

mapfile -t binaries < <(
  python3 - "$artifact_json" <<'PY'
import json
import sys

expected = {"utf16_entity_parse", "utf16_entity_allocations"}
found = {}
with open(sys.argv[1], encoding="utf-8") as artifacts:
    for line in artifacts:
        try:
            item = json.loads(line)
        except json.JSONDecodeError:
            continue
        target = item.get("target", {})
        executable = item.get("executable")
        name = target.get("name")
        if (
            item.get("reason") == "compiler-artifact"
            and target.get("kind") == ["bench"]
            and name in expected
            and executable
        ):
            found.setdefault(name, []).append(executable)

if set(found) != expected or any(len(paths) != 1 for paths in found.values()):
    raise SystemExit(f"expected one executable per UTF-16 benchmark, found {found!r}")
for name in sorted(expected):
    print(found[name][0])
PY
)

if [[ "${#binaries[@]}" -ne 2 ]]; then
  echo "Cargo did not report both UTF-16 benchmark executables" >&2
  exit 1
fi
parse_binary=""
allocation_binary=""
for binary in "${binaries[@]}"; do
  case "$(basename "$binary")" in
    utf16_entity_parse-*) parse_binary="$binary" ;;
    utf16_entity_allocations-*) allocation_binary="$binary" ;;
    *) echo "unexpected benchmark executable: $binary" >&2; exit 1 ;;
  esac
done
for binary in "$parse_binary" "$allocation_binary"; do
  if [[ ! -x "$binary" ]]; then
    echo "Cargo reported a missing or non-executable benchmark binary: $binary" >&2
    exit 1
  fi
done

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
    taskset -c "$cpu" "$parse_binary" >"$raw_csv"
  else
    "$parse_binary" >"$raw_csv"
  fi
done

allocation_csv="$output_dir/allocations.csv"
if command -v taskset >/dev/null 2>&1; then
  taskset -c "$cpu" "$allocation_binary" >"$allocation_csv"
else
  "$allocation_binary" >"$allocation_csv"
fi

python3 - "$output_dir" "$runs" <<'PY'
import csv
import statistics
import sys
from collections import defaultdict
from pathlib import Path

output_dir = Path(sys.argv[1])
runs = int(sys.argv[2])
header = [
    "workload",
    "text_bytes",
    "scalars",
    "entities",
    "mapped",
    "discarded",
    "sample",
    "current_first",
    "current_ns",
    "legacy_ns",
    "paired_ratio",
]
groups = defaultdict(list)

with (output_dir / "results.csv").open("w", newline="", encoding="utf-8") as combined:
    writer = csv.writer(combined, lineterminator="\n")
    writer.writerow(["process_run", *header])
    for run in range(1, runs + 1):
        raw_path = output_dir / "raw" / f"run-{run:03}.csv"
        with raw_path.open(newline="", encoding="utf-8") as raw:
            rows = list(csv.reader(raw))
        if not rows or rows[0] != header:
            raise SystemExit(f"unexpected CSV header in {raw_path}")
        for row in rows[1:]:
            if len(row) != len(header):
                raise SystemExit(f"malformed CSV row in {raw_path}: {row!r}")
            parsed = dict(zip(header, row))
            parsed["current_ns"] = float(parsed["current_ns"])
            parsed["legacy_ns"] = float(parsed["legacy_ns"])
            parsed["paired_ratio"] = float(parsed["paired_ratio"])
            groups[parsed["workload"]].append((run, parsed))
            writer.writerow([run, *row])

summary_header = [
    "workload",
    "text_bytes",
    "scalars",
    "entities",
    "mapped",
    "discarded",
    "median_current_ns",
    "median_legacy_ns",
    "median_process_ratio_of_medians",
    "median_paired_sample_ratio",
    "paired_ratio_p05",
    "paired_ratio_p95",
    "faster_process_runs",
    "process_runs",
    "paired_samples",
]
with (output_dir / "summary.csv").open("w", newline="", encoding="utf-8") as summary:
    writer = csv.writer(summary, lineterminator="\n")
    writer.writerow(summary_header)
    for workload, observations in sorted(groups.items()):
        current_by_run = defaultdict(list)
        legacy_by_run = defaultdict(list)
        paired_ratios = []
        for run, row in observations:
            current_by_run[run].append(row["current_ns"])
            legacy_by_run[run].append(row["legacy_ns"])
            paired_ratios.append(row["paired_ratio"])
        process_ratios = [
            statistics.median(current_by_run[run])
            / statistics.median(legacy_by_run[run])
            for run in sorted(current_by_run)
        ]
        paired_ratios.sort()
        p05 = paired_ratios[round(0.05 * (len(paired_ratios) - 1))]
        p95 = paired_ratios[round(0.95 * (len(paired_ratios) - 1))]
        representative = observations[0][1]
        writer.writerow(
            [
                workload,
                representative["text_bytes"],
                representative["scalars"],
                representative["entities"],
                representative["mapped"],
                representative["discarded"],
                f"{statistics.median(row['current_ns'] for _, row in observations):.2f}",
                f"{statistics.median(row['legacy_ns'] for _, row in observations):.2f}",
                f"{statistics.median(process_ratios):.6f}",
                f"{statistics.median(paired_ratios):.6f}",
                f"{p05:.6f}",
                f"{p95:.6f}",
                f"{sum(ratio < 1 for ratio in process_ratios)}/{len(process_ratios)}",
                len(process_ratios),
                len(paired_ratios),
            ]
        )
PY

parse_relative="${parse_binary#"$repo"/}"
allocation_relative="${allocation_binary#"$repo"/}"
{
  printf 'date_utc=%s\n' "$(date -u --iso-8601=seconds)"
  printf 'commit=%s\n' "$(git -C "$repo" rev-parse HEAD)"
  printf 'branch=%s\n' "$(git -C "$repo" branch --show-current)"
  printf 'worktree_dirty=%s\n' "$worktree_dirty"
  printf 'rustc=%s\n' "$(rustc +stable --version)"
  printf 'cargo=%s\n' "$(cargo +stable --version)"
  printf 'uname=%s\n' "$(uname -a)"
  printf 'cpu_model=%s\n' "$cpu_model"
  printf 'benchmark_profile=bench (opt-level 3, release assertions off)\n'
  printf 'timing_allocator=Rust default System allocator\n'
  printf 'allocation_counter=separate executable with counting GlobalAlloc\n'
  printf 'timing_binary=%s\n' "$parse_relative"
  printf 'timing_binary_sha256=%s\n' "$(sha256sum "$parse_binary" | cut -d' ' -f1)"
  printf 'allocation_binary=%s\n' "$allocation_relative"
  printf 'allocation_binary_sha256=%s\n' "$(sha256sum "$allocation_binary" | cut -d' ' -f1)"
  printf 'legacy_base_sha=%s\n' \
    "$(python3 - "$repo/crates/teloxide-core/benches/support/utf16_entity_workloads.rs" <<'PY'
import re
import sys
from pathlib import Path

source = Path(sys.argv[1]).read_text(encoding="utf-8")
match = re.search(r'^pub const LEGACY_BASE_SHA: &str = "([0-9a-f]{40})";$', source, re.M)
if match is None:
    raise SystemExit("could not read the pinned legacy baseline SHA")
print(match.group(1))
PY
    )"
  printf 'parser_source_sha256=%s\n' \
    "$(sha256sum "$repo/crates/teloxide-core/src/types/message_entity.rs" | cut -d' ' -f1)"
  printf 'offset_helper_source_sha256=%s\n' \
    "$(sha256sum "$repo/crates/teloxide-core/src/types/utf16_offset.rs" | cut -d' ' -f1)"
  printf 'workload_source_sha256=%s\n' \
    "$(sha256sum "$repo/crates/teloxide-core/benches/support/utf16_entity_workloads.rs" | cut -d' ' -f1)"
  printf 'process_runs=%s\n' "$runs"
  printf 'samples_per_process=9\nparses_per_sample=50000\n'
  printf 'cpu_affinity=%s\n' "$affinity"
  printf 'cpu_request=%s\n' "$cpu"
} >"$output_dir/metadata.txt"

printf 'Raw paired process CSVs: %s/raw/\nCombined samples: %s/results.csv\n' \
  "$output_dir" "$output_dir"
printf 'Summary statistics: %s/summary.csv\nAllocation counts: %s/allocations.csv\n' \
  "$output_dir" "$output_dir"
printf 'Metadata: %s/metadata.txt\n' "$output_dir"
