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
- Each invocation creates a distinct run directory under --out. Its
  summary.json records that run alone, along with the exact source and
  toolchain. Existing results are never rewritten.
- Target directories are isolated per run and graph. Warm/incremental
  probes seed the graph first when no cold measurement is requested.
  Only clean Git checkouts are accepted; fetch locked dependencies first.
- The script exits nonzero if any requested probe fails. Target artifacts
  are removed after the graph unless --keep-targets is supplied.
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
import tempfile
import time
from datetime import datetime, timezone
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent

GRAPHS = {
    "core-default": ["-p", "teloxide-core"],
    "core-minimal": ["-p", "teloxide-core", "--no-default-features"],
    "teloxide-default": ["-p", "teloxide"],
    "teloxide-minimal": ["-p", "teloxide", "--no-default-features"],
    "teloxide-drafter": ["-p", "teloxide", "--features", "drafter"],
    "teloxide-macros": ["-p", "teloxide", "--no-default-features", "--features", "macros"],
}

# Leaf files for incremental probes: (graph, file touched)
INCREMENTAL_PROBES = {
    "types": ("core-default", "crates/teloxide-core/src/types/message.rs"),
    "outbound": ("core-default", "crates/teloxide-core/src/outbound/mod.rs"),
    "render": ("teloxide-default", (
        "crates/teloxide-renderer/src/render.rs",
        "crates/teloxide/src/utils/render.rs",
    )),
    "drafter": ("teloxide-drafter", "crates/teloxide/src/drafter/mod.rs"),
    "dispatcher": ("teloxide-default", "crates/teloxide/src/dispatching.rs"),
}


def rusage():
    r = resource.getrusage(resource.RUSAGE_CHILDREN)
    return r.ru_utime + r.ru_stime, r.ru_maxrss


def timing_stamp(target_dir):
    path = target_dir / "cargo-timings" / "cargo-timing.html"
    try:
        info = path.stat()
    except FileNotFoundError:
        return None
    return path, info.st_ino, info.st_mtime_ns, info.st_size


def run_cargo(label, target_dir, tmpdir, jobs, extra_args):
    before_cpu, _ = rusage()
    start = time.monotonic()
    previous_timing = timing_stamp(target_dir)
    env = dict(os.environ)
    env["CARGO_TARGET_DIR"] = str(target_dir)
    env["TMPDIR"] = str(tmpdir)
    env["CARGO_NET_OFFLINE"] = "true"
    cmd = [
        "cargo", "check", "--locked", "--offline", "-j", str(jobs),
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
    current_timing = timing_stamp(target_dir)
    if current_timing is not None and current_timing != previous_timing:
        timing_dst.write_bytes(current_timing[0].read_bytes())
    else:
        timing_note = "no fresh cargo-timing.html produced by this run"
    result = {
        "label": label,
        "exit_code": proc.returncode,
        "wall_s": round(wall, 2),
        "cpu_s": round(after_cpu - before_cpu, 2),
        "largest_child_rss_kb_cumulative": maxrss_kb,
        "crates_checked": compiled,
        "timings_html": (str(timing_dst.relative_to(tmpdir.parent.parent))
                         if timing_note is None else None),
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
    ap.add_argument("--keep-targets", action="store_true",
                    help="keep temporary cargo target directories after each graph")
    args = ap.parse_args()

    def selection(raw, valid, option):
        values = raw.split(",")
        if any(value not in valid for value in values) or len(set(values)) != len(values):
            ap.error(f"{option} must be a comma-separated selection from {', '.join(valid)}")
        return values

    graphs = selection(args.graphs, GRAPHS, "--graphs")
    modes = selection(args.modes, ("cold", "warm", "incremental"), "--modes")
    if args.jobs < 1:
        ap.error("--jobs must be positive")
    if "incremental" in modes:
        uncovered = set(graphs) - {graph for graph, _ in INCREMENTAL_PROBES.values()}
        if "cold" not in modes and "warm" not in modes and uncovered:
            ap.error(f"no incremental probe for: {', '.join(sorted(uncovered))}")

    out = Path(args.out).resolve()
    if out == REPO or REPO in out.parents:
        ap.error("--out must be outside the repository")
    status = subprocess.check_output(
        ["git", "status", "--porcelain"], cwd=REPO, text=True
    ).strip()
    if status:
        ap.error("benchmark requires a clean checkout")
    sha = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=REPO, text=True).strip()
    rustc = subprocess.check_output(["rustc", "--version", "--verbose"], cwd=REPO, text=True).strip()
    cargo = subprocess.check_output(["cargo", "--version", "--verbose"], cwd=REPO, text=True).strip()
    out.mkdir(parents=True, exist_ok=True)
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    run = Path(tempfile.mkdtemp(prefix=f"{stamp}-{sha[:12]}-", dir=out))
    summary = {
        "git_sha": sha,
        "rustc": rustc,
        "cargo": cargo,
        "jobs": args.jobs,
        "graphs": {g: GRAPHS[g] for g in graphs},
        "modes": modes,
        "results": [],
    }
    summary_path = run / "summary.json"

    def record(row):
        summary["results"].append(row)
        staging = summary_path.with_suffix(".tmp")
        staging.write_text(json.dumps(summary, indent=2) + "\n")
        staging.replace(summary_path)
        return row["exit_code"] == 0

    failed = False
    for graph in graphs:
        target = run / graph / "target"
        tmpdir = run / graph / "tmp"
        tmpdir.mkdir(parents=True)
        probes = [(name, paths) for name, (owner, paths) in INCREMENTAL_PROBES.items()
                  if owner == graph and "incremental" in modes]
        if "cold" not in modes and "warm" not in modes and not probes:
            continue
        try:
            setup_mode = "cold" if "cold" in modes else "seed"
            setup = run_cargo(f"{graph}-{setup_mode}", target, tmpdir, args.jobs, GRAPHS[graph])
            if not record(setup):
                failed = True
                continue
            if "warm" in modes:
                result = run_cargo(f"{graph}-warm", target, tmpdir, args.jobs, GRAPHS[graph])
                failed = (not record(result)) or failed
                if result["exit_code"]:
                    continue
            for probe, paths in probes:
                paths = (paths,) if isinstance(paths, str) else paths
                leaf = next((REPO / p for p in paths if (REPO / p).is_file()), None)
                label = f"{graph}-incr-{probe}"
                if leaf is None:
                    record({"label": label, "exit_code": 1, "note": f"leaf missing: {paths}"})
                    failed = True
                    continue
                before = leaf.stat()
                try:
                    os.utime(leaf, None)
                    result = run_cargo(label, target, tmpdir, args.jobs, GRAPHS[graph])
                    result["leaf"] = str(leaf.relative_to(REPO))
                    failed = (not record(result)) or failed
                finally:
                    os.utime(leaf, ns=(before.st_atime_ns, before.st_mtime_ns))
        finally:
            if not args.keep_targets and target.exists():
                shutil.rmtree(target)

    print(f"summary: {summary_path}")
    return int(failed)

if __name__ == "__main__":
    sys.exit(main())
