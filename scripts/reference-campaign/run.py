#!/usr/bin/env python3
"""Replay ordinary shared wire cases against two crates and render cases against TDLib."""
import argparse
import hashlib
import itertools
import json
import os
from pathlib import Path
import random
import subprocess
import tomllib

UPSTREAM_REV = "fc4a1592fc9c610ea04c40b36f6e84b78d98ee50"  # upstream v0.17.0
REGRESSION_FIXTURE = "upstream-message-entity-v0.17.0.jsonl"
ADAPTER = """
use std::io::{self, BufRead, Write};
use reference_core::types::{ChatId, MessageEntity, MessageEntityRef};
use serde_json::{json, Value};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let output = io::stdout();
    let mut output = io::BufWriter::new(output.lock());
    for line in io::stdin().lock().lines() {
        let input: Value = serde_json::from_str(&line?)?;
        let chat: ChatId = serde_json::from_value(input["chat"].clone())?;
        let entities: Vec<MessageEntity> = serde_json::from_value(input["entities"].clone())?;
        let mut projected = json!({"chat": chat, "text": input["text"], "entities": entities});
        if let Some(fixture_id) = input.get("fixture_id") {
            let text = input["text"].as_str().ok_or("regression fixture text must be a string")?;
            let spans = MessageEntityRef::parse(text, &entities);
            let projected_spans = spans.iter().map(|span| span.text()).collect::<Vec<_>>();
            projected["fixture_id"] = fixture_id.clone();
            projected["spans"] = json!(projected_spans);
        }
        writeln!(output, "{projected}")?;
    }
    output.flush()?;
    Ok(())
}
"""


def git(tree, *args):
    return subprocess.check_output(["git", "-C", tree, *args], text=True).strip()


def corpus(seed, count):
    rng = random.Random(seed)
    chars = ["a", "Z", " ", "Ж", "ą", "é", "界", "🎉", "☀", "👩‍🔬", "e\u0301", "\n"]
    kinds = ["bold", "italic", "underline", "strikethrough", "spoiler", "code"]
    def width(s):
        return len(s.encode("utf-16-le")) // 2

    for _ in range(count):
        prefix, marked, suffix = [
            "".join(rng.choices(chars, k=rng.randrange(1, 21))) for _ in range(3)
        ]
        entity = {
            "type": rng.choice(kinds), "offset": width(prefix), "length": width(marked)
        }
        chat = rng.choice([rng.randrange(1, 10**12), -rng.randrange(1, 10**12)])
        yield {"chat": chat, "text": prefix + marked + suffix, "entities": [entity]}


def compare(fixture, left, right, count):
    with open(fixture) as source, open(left) as candidate, open(right) as upstream:
        rows = itertools.zip_longest(source, candidate, upstream)
        checked = 0
        for line, (x, y, z) in enumerate(rows, 1):
            if None in (x, y, z):
                raise ValueError(f"line count differs at case {line}")
            original, observed, expected = [json.loads(v) for v in (x, y, z)]
            if observed != expected or observed != original:
                raise ValueError(json.dumps({
                    "case": line, "input": original, "candidate": observed, "upstream": expected
                }))
            checked = line
        if checked != count:
            raise ValueError(f"expected {count} cases, found {checked}")


def regression_cases(raw):
    cases = []
    ids = set()
    for line, record in enumerate(map(json.loads, raw.splitlines()), 1):
        case_id = record["id"]
        wire = record["wire"]
        expected = record["expected_spans"]
        if (not isinstance(case_id, str) or not case_id or case_id in ids
                or not isinstance(record["upstream_test"], str) or not record["upstream_test"]
                or not isinstance(expected, list)
                or not all(isinstance(span, str) for span in expected)
                or set(wire) != {"chat", "text", "entities"}
                or not isinstance(wire["chat"], int)
                or not isinstance(wire["text"], str)
                or not isinstance(wire["entities"], list)
                or len(expected) != len(wire["entities"])):
            raise ValueError(f"invalid or duplicate upstream regression fixture at line {line}")
        ids.add(case_id)
        cases.append(({"fixture_id": case_id, **wire}, expected))
    if not cases:
        raise ValueError("the upstream regression fixture must not be empty")
    return cases


def compare_regressions(cases, candidate, upstream):
    with open(candidate) as left, open(upstream) as right:
        for index, (case, candidate_line, upstream_line) in enumerate(
            itertools.zip_longest(cases, left, right), 1
        ):
            if None in (case, candidate_line, upstream_line):
                raise ValueError(f"upstream regression line count differs at case {index}")
            (wire, expected_spans) = case
            expected = {**wire, "spans": expected_spans}
            observed = json.loads(candidate_line)
            reference = json.loads(upstream_line)
            if observed != expected or reference != expected:
                raise ValueError(json.dumps({
                    "fixture": wire["fixture_id"], "expected": expected,
                    "candidate": observed, "upstream": reference,
                }, ensure_ascii=False))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", type=Path)
    parser.add_argument("--oracle", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--cases", type=int, default=100_000)
    parser.add_argument("--seed", type=int, action="append")
    parser.add_argument("--timeout", type=int, default=3600, help="per command, in seconds")
    parser.add_argument("--toolchain", default="stable")
    parser.add_argument("--prefetch", action="store_true",
                        help="allow Cargo dependency resolution/download before offline tests")
    parser.add_argument("--corpus-only", action="store_true", help="generate cases without running adapters")
    args = parser.parse_args()
    seeds = [156159, 271828, 314159] if args.seed is None else args.seed
    if not 1 <= args.cases <= 200_000 or not 1 <= len(seeds) <= 32 or len(set(seeds)) != len(seeds):
        parser.error("use 1–200000 cases per lane and 1–32 distinct seeds")
    if any(not 0 <= seed < 2**64 for seed in seeds) or not 1 <= args.timeout <= 86_400:
        parser.error("seeds must be u64 and timeout must be 1–86400 seconds")
    root = Path(git(Path(__file__).parent, "rev-parse", "--show-toplevel"))
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    if any(out.iterdir()):
        parser.error("results directory must be empty")
    candidate_rev = git(root, "rev-parse", "HEAD")
    if not args.corpus_only:
        if args.upstream is None or args.oracle is None:
            parser.error("--upstream and --oracle are required unless --corpus-only")
        upstream = args.upstream.resolve(strict=True)
        oracle = args.oracle.resolve(strict=True)
        if not os.access(oracle, os.X_OK):
            parser.error("TDLib oracle is not executable")
        if git(upstream, "rev-parse", "HEAD") != UPSTREAM_REV:
            parser.error(f"upstream must be pinned v0.17.0 ({UPSTREAM_REV})")
        for tree in [root, upstream]:
            if git(tree, "status", "--porcelain", "--untracked-files=no"):
                parser.error(f"commit or clean tracked changes before running: {tree}")
    checked_in = (root / "scripts/reference-campaign" / REGRESSION_FIXTURE).read_bytes()
    regressions = regression_cases(checked_in)
    regression_input = out / "wire-regressions.input.jsonl"
    (out / REGRESSION_FIXTURE).write_bytes(checked_in)
    with regression_input.open("w", encoding="utf-8") as handle:
        for wire, _ in regressions:
            print(json.dumps(wire), file=handle)
    manifest = {
        "candidate": candidate_rev, "cases": args.cases, "seeds": seeds,
        "regressions": {
            "fixture": REGRESSION_FIXTURE, "cases": len(regressions),
            "sha256": hashlib.sha256(checked_in).hexdigest(),
        },
    }
    for seed in seeds:
        with (out / f"{seed}.jsonl").open("w") as handle:
            for row in corpus(seed, args.cases):
                print(json.dumps(row), file=handle)
    if args.corpus_only:
        (out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
        return

    cargo = ["cargo", f"+{args.toolchain}"]
    with oracle.open("rb") as f:
        manifest["oracle_sha256"] = hashlib.file_digest(f, "sha256").hexdigest()
    manifest.update(upstream=UPSTREAM_REV, cargo=subprocess.check_output([*cargo, "-V"], text=True).strip())
    (out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    env = os.environ.copy()
    # Runs existing local test programs only; do not pass registry credentials to them.
    for key in list(env):
        if key.startswith("CARGO_REGISTRY") and key.endswith("_TOKEN"):
            del env[key]
    env.update(CARGO_TARGET_DIR=str(out / "target"), CARGO_INCREMENTAL="0")
    env.setdefault("CARGO_BUILD_JOBS", "2")
    env.setdefault("CARGO_PROFILE_DEV_DEBUG", "0")
    env.setdefault("CARGO_PROFILE_TEST_DEBUG", "0")

    def record(lane, result):
        print(f"{lane}\t{result}", flush=True)
        with (out / "status.tsv").open("a") as f:
            print(f"{lane}\t{result}", file=f)

    def run(lane, command, extra=None, stdin=None, stdout=None):
        with (out / f"{lane}.log").open("wb") as log:
            try:
                subprocess.run(
                    ["timeout", "--kill-after=20s", f"{args.timeout}s", *command],
                    env=env | (extra or {}), stdin=stdin, stdout=stdout or log,
                    stderr=log, check=True,
                )
            except subprocess.CalledProcessError as e:
                record(lane, f"FAIL:{e.returncode}")
                raise SystemExit(f"see {out / (lane + '.log')}") from e
        record(lane, "PASS")

    for name, tree in [("candidate", root), ("upstream", upstream)]:
        core = tree / "crates/teloxide-core"
        crate = tomllib.loads((core / "Cargo.toml").read_text())["package"]["name"]
        project = out / name
        (project / "src").mkdir(parents=True)
        (project / "src/main.rs").write_text(ADAPTER)
        (project / "Cargo.toml").write_text(
            f'[package]\nname = "reference-wire-{name}"\nversion = "0.0.0"\nedition = "2021"\n'
            f'[workspace]\n[dependencies]\nserde_json = "1"\n[dependencies.reference_core]\n'
            f'package = {json.dumps(crate)}\npath = {json.dumps(str(core))}\ndefault-features = false\n'
        )
        manifest_args = ["--manifest-path", str(project / "Cargo.toml")]
        lock_options = [] if args.prefetch else ["--offline"]
        run(f"lock-{name}", [*cargo, "generate-lockfile", *lock_options, *manifest_args])
        if args.prefetch:
            run(f"fetch-{name}", [*cargo, "fetch", "--locked", *manifest_args])
        run(f"build-{name}", [*cargo, "build", "--locked", "--offline", *manifest_args])

    for name in ("candidate", "upstream"):
        with regression_input.open("rb") as src, (out / f"wire-regressions.{name}.jsonl").open("wb") as dst:
            binary = out / f"target/debug/reference-wire-{name}"
            run(f"wire-regressions-{name}", [binary], stdin=src, stdout=dst)
    try:
        compare_regressions(
            regressions, out / "wire-regressions.candidate.jsonl", out / "wire-regressions.upstream.jsonl",
        )
    except ValueError as error:
        (out / "wire-regressions-compare.log").write_text(str(error) + "\n", encoding="utf-8")
        record("wire-regressions-compare", "FAIL")
        raise SystemExit(f"see {out / 'wire-regressions-compare.log'}") from error
    record("wire-regressions-compare", f"PASS:{len(regressions)}")

    harness = root / "fuzz/entity-proptest/Cargo.toml"
    if args.prefetch:
        run("fetch-tdlib-harness", [*cargo, "fetch", "--locked", "--manifest-path", str(harness)])
    for seed in seeds:
        fixture = out / f"{seed}.jsonl"
        for name in ["candidate", "upstream"]:
            with fixture.open("rb") as src, (out / f"{seed}.{name}.jsonl").open("wb") as dst:
                binary = out / f"target/debug/reference-wire-{name}"
                run(f"wire-{name}-{seed}", [binary], stdin=src, stdout=dst)
        try:
            compare(fixture, out / f"{seed}.candidate.jsonl", out / f"{seed}.upstream.jsonl", args.cases)
        except ValueError as e:
            (out / f"wire-compare-{seed}.log").write_text(str(e) + "\n")
            record(f"wire-compare-{seed}", "FAIL")
            raise SystemExit(f"see {out / f'wire-compare-{seed}.log'}") from e
        record(f"wire-compare-{seed}", f"PASS:{args.cases}")

        extra = {
            "TDLIB_MARKDOWN_ORACLE": str(oracle),
            "TDLIB_ORACLE_CASES": str(args.cases),
            "TDLIB_ORACLE_SEED": str(seed),
        }
        cmd = [*cargo, "test", "--offline", "--locked", "--manifest-path", str(harness),
               "--features", "tdlib-oracle"]
        run(f"tdlib-primitives-{seed}", [*cmd, "--test", "tdlib_primitives", "--", "--nocapture"], extra)
        for shape, test in [
            ("html", "tdlib_renderer_roundtrip_html"),
            ("markdown", "tdlib_renderer_roundtrip_markdown"),
            ("inline-boundaries", "tdlib_markdown_generated_inline_boundaries"),
            ("plain-unicode", "tdlib_renderer_roundtrip_generated_plain_text"),
            ("private-use", "tdlib_renderer_roundtrip_generated_private_use"),
            ("blockquote", "tdlib_renderer_roundtrip_blockquotes"),
            ("html-pre", "tdlib_renderer_roundtrip_html_pre"),
        ]:
            run(f"tdlib-{shape}-{seed}", [*cmd, "--test", "tdlib_roundtrip",
                 test, "--", "--exact", "--nocapture"], extra)


if __name__ == "__main__":
    main()
