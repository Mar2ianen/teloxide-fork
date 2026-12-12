#!/usr/bin/env python3
"""Pinned build-baseline harness for the modular-decomposition work.

Measures cold / warm / incremental `cargo check` runs for fixed feature
graphs with identical toolchain and job count, recording wall time, CPU
time, largest-child RSS, compiled-crate count and `--timings` output.
Results are written outside the repository (see --out); only the summary
table is intended to be copied into the decomposition document.

Usage:
    python3 scripts/modular-baseline.py --out /path/to/results \
        [--graphs core-default,...] [--modes cold,warm,incremental] [--jobs N]

Semantics:
- One target directory per graph (`<out>/<graph>/target`) shared by all
  modes and across invocations with the same --out.
- `cold` deletes that target directory first, so a repeated cold run is
  genuinely cold. `warm`/`incremental` reuse it; running them without a
  prior cold on a fresh --out simply builds everything on first use.
- Each invocation appends to `<out>/summary.json` (previous results are
  preserved) and also writes a timestamped copy. Exit code is nonzero
  if any cargo run failed.
- RSS: `ru_maxrss` from RUSAGE_CHILDREN is the largest RSS of any single
  waited child so far in this process (the cargo driver), a cumulative
  maximum — not a per-run peak and not the sum of parallel rustc
  processes. It is recorded as `largest_child_rss_kb_cumulative`.
"""

import argparse
import json
import os
import resource
import shutil
import subprocess
import sys
import time
from datetime import datetime, timezone
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent

GRAPHS = {
    "core-default": ["-p", "teloxide-core"],
    "core-minimal": ["-p", "teloxide-core", "--no-default-features"],
    "teloxide-default": ["-p", "teloxide"],
    "teloxide-minimal": ["-p", "teloxide", "--no-default-features"],
    "teloxide-macros": ["-p", "teloxide", "--no-default-features", "--features", "macros"],
}

# Leaf files for incremental probes: (graph, file touched)
INCREMENTAL_PROBES = {
    "types": ("core-default", "crates/teloxide-core/src/types/message.rs"),
    "outbound": ("core-default", "crates/teloxide-core/src/outbound/mod.rs"),
    "render": ("teloxide-default", "crates/teloxide/src/utils/render.rs"),
    "drafter": ("teloxide-default", "crates/teloxide/src/drafter/mod.rs"),
    "dispatcher": ("teloxide-default", "crates/teloxide/src/dispatching.rs"),
}


def rusage():
    r = resource.getrusage(resource.RUSAGE_CHILDREN)
    return r.ru_utime + r.ru_stime, r.ru_maxrss


def newest_timings(target_dir):
    candidates = sorted(
        target_dir.rglob("cargo-timing.html"), key=lambda p: p.stat().st_mtime
    )
    if not candidates:
        return None
    return candidates[-1]


def run_cargo(label, target_dir, tmpdir, jobs, extra_args):
    before_cpu, _ = rusage()
    start = time.monotonic()
    start_wall = time.time()
    env = dict(os.environ)
    env["CARGO_TARGET_DIR"] = str(target_dir)
    env["TMPDIR"] = str(tmpdir)
    env["CARGO_NET_OFFLINE"] = "true"
    cmd = [
        "cargo", "check", "--offline", "-j", str(jobs),
        "--timings", *extra_args,
    ]
    proc = subprocess.run(
        cmd, cwd=REPO, env=env, capture_output=True, text=True,
    )
    wall = time.monotonic() - start
    after_cpu, maxrss_kb = rusage()
    compiled = sum(
        1 for line in proc.stderr.splitlines()
        if line.startswith(("   Compiling", "    Checking"))
    )
    timing_dst = tmpdir.parent / f"{label}-timings.html"
    timing_note = None
    newest = newest_timings(target_dir) if target_dir.exists() else None
    # Only accept timings written by this run (mtime after run start);
    # otherwise cargo failed early and the file would be stale.
    if newest is not None and newest.stat().st_mtime >= start_wall - 1.0:
        timing_dst.write_bytes(newest.read_bytes())
    else:
        timing_note = "no fresh cargo-timing.html produced by this run"
    result = {
        "label": label,
        "exit_code": proc.returncode,
        "wall_s": round(wall, 2),
        "cpu_s": round(after_cpu - before_cpu, 2),
        "largest_child_rss_kb_cumulative": maxrss_kb,
        "crates_checked": compiled,
        "timings_html": timing_dst.name if timing_dst.exists() and timing_note is None else None,
    }
    if timing_note:
        result["timings_note"] = timing_note
    if proc.returncode != 0:
        result["stderr_tail"] = proc.stderr[-2000:]
    print(f"{label}: wall={result['wall_s']}s cpu={result['cpu_s']}s "
          f"rss_kb={maxrss_kb} crates={compiled} exit={proc.returncode}", flush=True)
    return result


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True, help="results dir (outside repo)")
    ap.add_argument("--graphs", default=",".join(GRAPHS),
                    help="comma-separated graph names")
    ap.add_argument("--modes", default="cold,warm,incremental",
                    help="comma-separated modes: cold,warm,incremental")
    ap.add_argument("--jobs", type=int,
                    default=int(os.environ.get("MODULAR_BASELINE_JOBS") or 0) or os.cpu_count() or 4,
                    help="cargo jobs, pinned identical across compared runs; "
                         "default: $MODULAR_BASELINE_JOBS or cpu_count")
    args = ap.parse_args()

    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    (out / "tmp").mkdir(exist_ok=True)

    rustc = subprocess.run(["rustc", "--version"], capture_output=True, text=True).stdout.strip()
    cargo = subprocess.run(["cargo", "--version"], capture_output=True, text=True).stdout.strip()
    sha = subprocess.run(
        ["git", "rev-parse", "HEAD"], cwd=REPO, capture_output=True, text=True
    ).stdout.strip()

    summary_path = out / "summary.json"
    if summary_path.exists():
        summary = json.loads(summary_path.read_text())
    else:
        summary = {"results": []}
    summary.update({
        "git_sha": sha,
        "rustc": rustc,
        "cargo": cargo,
        "jobs": args.jobs,
    })
    summary.setdefault("results", [])
    new_results = []

    graphs = [g for g in args.graphs.split(",") if g]
    modes = [m for m in args.modes.split(",") if m]

    for graph in graphs:
        target = out / graph / "target"
        tmpdir = out / graph / "tmp"
        tmpdir.mkdir(parents=True, exist_ok=True)
        if "cold" in modes:
            if target.exists():
                shutil.rmtree(target)
            r = run_cargo(f"{graph}-cold", target, tmpdir, args.jobs, GRAPHS[graph])
            summary["results"].append(r); new_results.append(r)
        if "warm" in modes:
            r = run_cargo(f"{graph}-warm", target, tmpdir, args.jobs, GRAPHS[graph])
            summary["results"].append(r); new_results.append(r)
        if "incremental" in modes:
            for probe, (probe_graph, rel) in INCREMENTAL_PROBES.items():
                if probe_graph != graph:
                    continue
                leaf = REPO / rel
                if not leaf.exists():
                    summary["results"].append(
                        {"label": f"{graph}-incr-{probe}", "exit_code": None,
                         "note": f"leaf missing: {rel}"})
                    continue
                os.utime(leaf, None)
                r = run_cargo(f"{graph}-incr-{probe}", target, tmpdir,
                              args.jobs, GRAPHS[graph])
                summary["results"].append(r); new_results.append(r)

    summary_path.write_text(json.dumps(summary, indent=2))
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    stamped = out / f"summary-{stamp}.json"
    stamped.write_text(json.dumps(summary, indent=2))
    print(f"summary: {summary_path} (copy: {stamped})")

    return 1 if any(r.get("exit_code") not in (0, None) for r in new_results) else 0


if __name__ == "__main__":
    sys.exit(main())
