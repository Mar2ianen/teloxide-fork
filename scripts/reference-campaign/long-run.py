#!/usr/bin/env python3
"""Sealed, offline local shards of existing ordinary semantic reference checks."""

import argparse
import datetime as dt
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import sys
import time

sys.dont_write_bytecode = True
from run import UPSTREAM_REV, compare, corpus

ROOT = Path(__file__).resolve().parents[2]
TDLIB = "f10611ee1f03f91ddae8185483a1ccfd3d664668"
TBA = "5df614c91dab8662cfbb24a501ec89949fdcfebb"
ROLES = ("oracle", "wire-candidate", "wire-upstream", "render-tests", "url-tests", "dump-find")
RENDER = (
    "tdlib_renderer_roundtrip_html",
    "tdlib_renderer_roundtrip_markdown",
    "tdlib_markdown_generated_inline_boundaries",
    "tdlib_renderer_roundtrip_generated_plain_text",
)
URL_BUILDERS = (
    "profile_round_trip", "message_round_trip", "private_message_round_trip",
    "bot_start_round_trip", "id_urls_round_trip", "story_round_trip",
)
LANES = ("wire", "render", "url-builders", "url-entities")
MIN_FREE = 20 * (1 << 30)


def digest(path):
    with open(path, "rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def encode(data):
    return json.dumps(data, indent=2, sort_keys=True) + "\n"


def exclusive(path, data):
    with path.open("x", encoding="utf-8") as file:
        file.write(encode(data))


def git(tree, *args):
    return subprocess.check_output(["git", "-C", tree, *args], text=True).strip()


def check_checkout(tree, revision):
    if not re.fullmatch(r"[a-f0-9]{40}", revision) or git(tree, "rev-parse", "HEAD") != revision:
        raise ValueError(f"{tree}: checkout != exact approved commit {revision}")
    if git(tree, "status", "--porcelain", "--untracked-files=normal"):
        raise ValueError(f"{tree}: checkout must be clean")


def seeds(commit, master_seed, count):
    # The same immutable matrix is never recomputed from wall time or RNG state.
    out = [
        int.from_bytes(
            hashlib.sha256(f"telorite-ordinary-v1:{commit}:{master_seed}:{idx}".encode()).digest()[:8],
            "big",
        )
        for idx in range(count)
    ]
    if len(set(out)) != count or set(out) & {156159, 271828, 314159}:
        raise ValueError("seed collision; choose a different master seed")
    return out


def seal(args):
    check_checkout(ROOT, args.commit)
    upstream = args.upstream.resolve(strict=True)
    check_checkout(upstream, UPSTREAM_REV)
    if not (1 <= args.cases <= 100_000 and 1 <= args.shards <= 32):
        raise ValueError("require 1..100000 cases, 1..32 shards")
    if not 0 <= args.master_seed < 2**64:
        raise ValueError("master seed must be a u64")
    workflow = (ROOT / ".github/workflows/prerelease-reference.yml").read_text()
    if any(revision not in workflow for revision in (TDLIB, TBA, UPSTREAM_REV)):
        raise ValueError("reference workflow pins changed; review this runner")
    output = args.out.resolve()
    if output.is_relative_to(ROOT) or output.is_relative_to(upstream):
        raise ValueError("output must be outside both source checkouts")
    binaries = {}
    for arg in args.binary:
        role, sep, raw = arg.partition("=")
        if not sep or role not in ROLES or role in binaries:
            raise ValueError(f"unknown or duplicate binary role: {role}")
        exe = Path(raw).resolve(strict=True)
        if not exe.is_file() or not os.access(exe, os.X_OK):
            raise ValueError(f"not an executable file: {exe}")
        binaries[role] = {"path": str(exe), "sha256": digest(exe)}
    if set(binaries) != set(ROLES):
        raise ValueError(f"missing binary roles: {sorted(set(ROLES) - set(binaries))}")
    evidence = args.build_record.resolve(strict=True)
    record = json.loads(evidence.read_bytes())
    expected = {
        "candidate": args.commit, "upstream": UPSTREAM_REV, "tdlib": TDLIB, "tba": TBA,
        "binary_sha256": {name: item["sha256"] for name, item in binaries.items()},
    }
    for key, value in expected.items():
        if record.get(key) != value:
            raise ValueError(f"build record does not bind {key}")
    if not record.get("toolchains") or set(record.get("adapter_lock_sha256", {})) != {"candidate", "upstream"}:
        raise ValueError("record must identify toolchains and both resolved adapter lock digests")
    output.mkdir()
    exclusive(output / "plan.json", {
        "format": 1,
        "candidate": args.commit,
        "upstream": {"path": str(upstream), "commit": UPSTREAM_REV},
        "tdlib_source": TDLIB,
        "tba_source": TBA,
        "build_record": {"path": str(evidence), "sha256": digest(evidence)},
        "python": sys.version,
        "cases": args.cases,
        "seeds": seeds(args.commit, args.master_seed, args.shards),
        "master_seed": args.master_seed,
        "lanes": LANES,
        "binaries": binaries,
    })
    print(f"plan SHA256: {digest(output / 'plan.json')}")


def terminate(proc):
    try:
        os.killpg(proc.pid, signal.SIGTERM)
    except ProcessLookupError:
        pass
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        proc.wait()


def command(argv, work, deadline, env, stdin=None, stdout=None):
    remaining = deadline - time.monotonic()
    if remaining <= 0:
        raise TimeoutError("window expired")
    with (work / "command.log").open("ab") as log:
        proc = subprocess.Popen(
            list(map(str, argv)), cwd=work, env=env, stdin=stdin,
            stdout=stdout or log, stderr=log, start_new_session=True,
        )
        try:
            if proc.wait(timeout=remaining) != 0:
                raise RuntimeError(f"command exited {proc.returncode}: {argv[0]}")
        except (KeyboardInterrupt, subprocess.TimeoutExpired):
            terminate(proc)
            raise


def run_lane(plan, lane, seed, work, deadline):
    case_count = plan["cases"]
    paths = {name: item["path"] for name, item in plan["binaries"].items()}
    # No inherited registry, Telegram, Git or cloud credentials go to test programs.
    env = {
        "PATH": os.defpath, "HOME": str(work), "LANG": "C.UTF-8", "CARGO_NET_OFFLINE": "true",
        "TDLIB_MARKDOWN_ORACLE": paths["oracle"], "TDLIB_ORACLE_CASES": str(case_count),
        "TDLIB_ORACLE_SEED": str(seed), "RUST_TEST_THREADS": "1",
        "PROPTEST_CASES": str(case_count), "PROPTEST_RNG_SEED": str(seed),
        "PROPTEST_DISABLE_FAILURE_PERSISTENCE": "1", "PROPTEST_MAX_LOCAL_REJECTS": "1000000",
    }
    def run(argv, **kwargs):
        command(argv, work, deadline, env, **kwargs)

    def one_test(binary, test_name):
        # Rust's test harness succeeds when no test matched. Bind each exact
        # reviewed case and require exactly one executed, no ignored tests.
        log = work / f"{test_name}.stdout"
        with log.open("xb") as file:
            run([binary, test_name, "--exact", "--nocapture", "--test-threads=1"], stdout=file)
        if b"test result: ok. 1 passed; 0 failed; 0 ignored;" not in log.read_bytes():
            raise ValueError(f"expected exactly one executed test: {test_name}")

    if lane == "wire":
        input_path = work / "corpus.jsonl"
        with input_path.open("x", encoding="utf-8") as file:
            for row in corpus(seed, case_count):
                print(json.dumps(row), file=file)
        for side in ("candidate", "upstream"):
            with input_path.open("rb") as src, (work / f"{side}.jsonl").open("xb") as dst:
                run([paths[f"wire-{side}"]], stdin=src, stdout=dst)
        compare(input_path, work / "candidate.jsonl", work / "upstream.jsonl", case_count)
    elif lane == "render":
        for test in RENDER:
            one_test(paths["render-tests"], test)
    elif lane == "url-builders":
        for test in URL_BUILDERS:
            one_test(paths["url-tests"], test)
    elif lane == "url-entities":
        time_left = max(1, min(3600, int(deadline - time.monotonic())))
        run([sys.executable, Path(__file__).with_name("url-entities.py"),
             "--candidate", paths["dump-find"], "--oracle", paths["oracle"],
             "--out", work / "url", "--seed", seed, "--cases", case_count, "--timeout", time_left])
    else:
        raise ValueError(f"unknown lane: {lane}")


def state(path):
    results = sorted(path.glob("attempt-*"))
    if not results:
        return 0, "PENDING"
    status = results[-1] / "result.json"
    if not status.exists():
        return len(results), "INTERRUPTED"
    return len(results), json.loads(status.read_text())["status"]


def run_window(args):
    output = args.out.resolve()
    with (output / ".run.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        plan_file = output / "plan.json"
        if digest(plan_file) != args.plan_sha256:
            raise ValueError("plan digest changed")
        plan = json.loads(plan_file.read_bytes())
        if plan["format"] != 1 or plan["python"] != sys.version or tuple(plan["lanes"]) != LANES:
            raise ValueError("runner format, interpreter or lane set changed")
        check_checkout(ROOT, plan["candidate"])
        check_checkout(Path(plan["upstream"]["path"]), UPSTREAM_REV)
        for item in [plan["build_record"], *plan["binaries"].values()]:
            if digest(item["path"]) != item["sha256"]:
                raise ValueError(f"bound input changed: {item['path']}")
        if not (1 <= args.limit <= 32 and 1 <= args.seconds <= 8 * 3600):
            raise ValueError("limit 1..32 attempts and 1..28800 seconds per invocation")
        default_statuses = {"PENDING"}
        retry_statuses = {"TIMEOUT", "INTERRUPTED"}
        deadline = time.monotonic() + args.seconds
        rows = [(seed, lane, output / f"{seed:020d}" / lane)
                for seed in plan["seeds"] for lane in LANES]
        attempts = 0
        for seed, lane, path in rows:
            number, status = state(path)
            if args.status or attempts >= args.limit or time.monotonic() >= deadline:
                continue
            if status not in default_statuses and not (
                args.retry_timeout and status in retry_statuses and number < 3
            ):
                continue
            if shutil.disk_usage(output).free < MIN_FREE:
                raise ValueError("free space below 20 GiB; no new attempts started")
            work = path / f"attempt-{number + 1:04d}"
            work.mkdir(parents=True)
            result = {"seed": seed, "lane": lane, "started_utc": dt.datetime.now(dt.timezone.utc).isoformat()}
            start = time.monotonic()
            attempts += 1
            try:
                run_lane(plan, lane, seed, work, deadline)
                result["status"] = "PASS"
            except (TimeoutError, subprocess.TimeoutExpired) as error:
                result.update(status="TIMEOUT", detail=str(error))
            except KeyboardInterrupt:
                result["status"] = "INTERRUPTED"
                deadline = 0
            except (OSError, RuntimeError, ValueError) as error:
                result.update(status="FAIL", detail=str(error))
            result["elapsed_seconds"] = round(time.monotonic() - start, 3)
            exclusive(work / ".result.tmp", result)
            (work / ".result.tmp").rename(work / "result.json")
        counts = {}
        for seed, lane, path in rows:
            _, status = state(path)
            print(f"{seed}\t{lane}\t{status}")
            counts[status] = counts.get(status, 0) + 1
        print(encode(counts), end="")
        return 0 if all(value == "PASS" for value in counts) else 1


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="action", required=True)
    prep = sub.add_parser("seal")
    prep.add_argument("--out", type=Path, required=True)
    prep.add_argument("--commit", required=True)
    prep.add_argument("--upstream", type=Path, required=True)
    prep.add_argument("--build-record", type=Path, required=True)
    prep.add_argument("--binary", action="append", default=[])
    prep.add_argument("--cases", type=int, default=20_000)
    prep.add_argument("--shards", type=int, default=12)
    prep.add_argument("--master-seed", type=int, default=20261218)
    run = sub.add_parser("run")
    run.add_argument("--out", type=Path, required=True)
    run.add_argument("--plan-sha256", required=True)
    run.add_argument("--limit", type=int, default=8)
    run.add_argument("--seconds", type=int, default=2 * 3600)
    run.add_argument("--retry-timeout", action="store_true")
    run.add_argument("--status", action="store_true")
    args = parser.parse_args()
    if args.action == "seal":
        seal(args)
        return 0
    def cancel_window(_signum, _frame):
        raise KeyboardInterrupt

    signal.signal(signal.SIGTERM, cancel_window)
    return run_window(args)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(f"campaign blocked: {error}", file=sys.stderr)
        sys.exit(2)
