#!/usr/bin/env python3
"""Read-only Teloxide feature audit. Run from the pinned source checkout."""
import collections
import hashlib
import json
import os
import pathlib
import shlex
import shutil
import signal
import subprocess
import time

root = pathlib.Path.cwd()
out = pathlib.Path(os.environ["AUDIT_OUT"])
out.mkdir(parents=True, exist_ok=True)
pkg = os.environ["AUDIT_PACKAGE"]
shard = int(os.environ["AUDIT_SHARD"])
shards = int(os.environ["AUDIT_TOTAL"])
pin = os.environ["AUDIT_SHA"]
lint = ["-W", "clippy::pedantic", "-W", "clippy::nursery"]
toolchain = "nightly-2025-06-12"
common = ["--locked", "--all-targets", "--message-format=json"]
budget = 95 * 60
deadline = time.monotonic() + budget

def capture(name, cmd):
    result = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    (out / (name + ".stdout")).write_bytes(result.stdout)
    (out / (name + ".stderr")).write_bytes(result.stderr)
    return result

def write(name, obj):
    (out / name).write_text(json.dumps(obj, ensure_ascii=False, indent=2) + "\n")

head = capture("git-head", ["git", "rev-parse", "HEAD"]).stdout.decode().strip()
before = capture("git-before", ["git", "status", "--porcelain"]).stdout
assert head == pin and not before, (head, pin, before)
versions = {}
for label, cmd in {
    "rustc": ["rustc", "-Vv"], "cargo": ["cargo", "-Vv"],
    "clippy": ["cargo", "clippy", "-V"], "cargo-hack": ["cargo", "hack", "--version"],
    "platform": ["uname", "-a"], "rustc-cfg": ["rustc", "--print", "cfg"],
}.items():
    run = capture(label, cmd)
    assert run.returncode == 0, label
    versions[label] = run.stdout.decode()
meta = capture("cargo-metadata", ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"])
assert meta.returncode == 0
(out / "cargo-metadata.json").write_bytes(meta.stdout)
member = next(x for x in json.loads(meta.stdout)["packages"] if x["name"] == pkg)
os_rel = pathlib.Path("/etc/os-release")
write("environment.json", {
    "commit": head, "package": pkg, "shard": shard, "shards": shards, "versions": versions,
    "toolchain_channel": toolchain, "runner_image": os.environ.get("ImageVersion"),
    "os_release": os_rel.read_text() if os_rel.exists() else None,
    "cargo_lock_sha256": hashlib.sha256(pathlib.Path("Cargo.lock").read_bytes()).hexdigest(),
    "RUSTFLAGS": os.environ.get("RUSTFLAGS"), "cargo_flags": common, "clippy_flags": lint,
    "declared_features": member["features"], "cargo_targets": member["targets"],
    "documentation_targets_excluded_by_all_targets": True,
    "target_scope": "All Cargo targets that Cargo enables for the current host and requested features; no cross-compilation, doctests or running tests.",
    "scope": ("all cargo-hack deduplicated feature sets; no incompatible sets prefiltered" if pkg != "teloxide" else
              "deduplicated depth <= 2 plus full, default, all-features and explicit compound profiles; larger sets not exhaustively run"),
    "workflow_run": os.environ.get("GITHUB_RUN_ID"),
})
modes = [("powerset", ["--feature-powerset"] + (["--depth", "2"] if pkg == "teloxide" else []))]
if pkg == "teloxide":
    modes.append(("each-feature", ["--each-feature"]))
    features = member["features"]
    for s in ["full,nightly", "full,nightly,atomic-dialogue-storage", "full,nightly,drafter,rich-text", "sqlite-storage-rustls,postgres-storage-rustls,redis-storage,atomic-dialogue-storage,cbor-serializer,bincode-serializer", "sqlite-storage-nativetls,postgres-storage-nativetls,redis-storage,atomic-dialogue-storage,cbor-serializer,bincode-serializer"]:
        if all(f in features for f in s.split(",")):
            modes.append(("profile-" + str(len(modes)), ["--no-default-features", "--features", s]))
plans = {}
for lane, selection in modes:
    args = ["cargo", "hack", "clippy", "-p", pkg, "--print-command-list", *selection, *common, "--", *lint]
    result = capture("plan-" + lane, args)
    if result.returncode != 0:
        write("planning-error.json", {"phase": lane, "exit": result.returncode, "argv": args})
        raise SystemExit(2)
    for line in result.stdout.decode().splitlines():
        if not line.strip():
            continue
        argv = shlex.split(line)
        if argv[:2] != ["cargo", "clippy"] or "--manifest-path" not in argv or "--all-targets" not in argv or "--message-format=json" not in argv:
            raise RuntimeError(f"Unrecognized cargo-hack command: {line!r}")
        if (root / argv[argv.index("--manifest-path") + 1]).resolve() != pathlib.Path(member["manifest_path"]).resolve():
            raise RuntimeError(f"Unexpected manifest: {argv!r}")
        assert argv[argv.index("--") + 1:] == lint
        n = len(plans)
        p = plans.setdefault(tuple(argv), {"id": n, "argv": argv, "lanes": []})
        if lane not in p["lanes"]:
            p["lanes"].append(lane)
plan = list(plans.values())
assert plan, "cargo-hack produced no invocations"
for p in plan:
    argv = p["argv"]
    p.update({
        "features": argv[argv.index("--features") + 1].split(",") if "--features" in argv else [],
        "default_features": "--no-default-features" not in argv,
        "all_features": "--all-features" in argv,
        "assigned_shard": p["id"] % shards,
    })
write("plan.json", plan)
assigned = [p for p in plan if p["assigned_shard"] == shard]
run_dir = out / "runs"
run_dir.mkdir()
records = []
for p in assigned:
    remaining = deadline - time.monotonic()
    if remaining < 30:
        records.append({**p, "status": "not_run_budget"})
        continue
    tag = f'{p["id"]:05}'
    stdout = run_dir / (tag + ".cargo.jsonl")
    stderr = run_dir / (tag + ".stderr.log")
    begin = time.monotonic()
    timed_out = False
    with stdout.open("wb") as so, stderr.open("wb") as se:
        proc = subprocess.Popen(p["argv"], stdout=so, stderr=se, start_new_session=True)
        try:
            proc.wait(timeout=min(720, remaining - 20))
        except subprocess.TimeoutExpired:
            timed_out = True
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            proc.wait()
    counted = collections.Counter()
    error_codes = collections.Counter()
    unparsed_lines = 0
    build_finished = None
    with stdout.open("rb") as stream:
        for line in stream:
            try:
                event = json.loads(line)
            except (ValueError, UnicodeError):
                unparsed_lines += 1
                continue
            if event.get("reason") == "build-finished":
                build_finished = event.get("success")
            if event.get("reason") != "compiler-message":
                continue
            msg = event["message"]
            level = msg.get("level")
            counted[level] += 1
            if level == "error":
                error_codes[(msg.get("code") or {}).get("code") or "(unclassified rustc error)"] += 1
    if timed_out:
        status = "timeout"
    elif proc.returncode == 0 and build_finished is True:
        status = "ok"
    elif any(c.startswith("E") and c[1:].isdigit() for c in error_codes):
        status = "compiler_error"
    elif error_codes and all(c.startswith("clippy::") for c in error_codes):
        status = "lint_denied"
    elif proc.returncode != 0:
        status = "nonzero_unclassified"
    else:
        status = "incomplete_json"
    row = {**p, "status": status, "exit_code": proc.returncode, "wall_seconds": round(time.monotonic()-begin, 3),
           "stdout": str(stdout.relative_to(out)), "stderr": str(stderr.relative_to(out)), "diagnostics": dict(counted),
           "error_codes": dict(error_codes), "build_finished": build_finished, "non_json_stdout_lines": unparsed_lines}
    records.append(row)
    print(f"{pkg} [{shard}/{shards}] {tag}: {status}; {row['wall_seconds']}s; {dict(counted)}", flush=True)
write("results.json", records)
write("non-success.json", [p for p in records if p["status"] != "ok"])
write("compiler-errors.json", [p for p in records if p["status"] == "compiler_error"])
after = capture("git-after", ["git", "status", "--porcelain"]).stdout
write("summary.json", {"git_clean": not after, "plan_count": len(plan), "assigned_count": len(assigned),
                       "by_status": dict(collections.Counter(p["status"] for p in records))})
assert not after
