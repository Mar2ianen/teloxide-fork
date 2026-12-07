"""Offline deterministic differential runner. No network or credentials."""
import argparse
import hashlib
import platform
import json
import random
import subprocess
from pathlib import Path


def run(binary, rows, timeout):
    data = "".join("\t".join(map(str, row)) + "\n" for row in rows)
    result = subprocess.run(
        [str(binary.resolve())], input=data, text=True, capture_output=True,
        timeout=timeout, check=True,
    )
    lines = result.stdout.splitlines()
    if len(lines) != len(rows):
        raise RuntimeError(f"transport: expected {len(rows)} replies, got {len(lines)}")
    return lines


def hx(s):
    return s.encode("utf-8").hex()


def boundaries(s):
    offsets = [0]
    for char in s:
        offsets.append(offsets[-1] + (2 if ord(char) > 0xffff else 1))
    return offsets


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--rust", type=Path, required=True)
    p.add_argument("--native", type=Path, required=True)
    p.add_argument("--seed", type=int, default=174175)
    p.add_argument("--cases", type=int, default=256)
    p.add_argument("--timeout", type=int, default=120)
    p.add_argument("--benchmark", action="store_true")
    p.add_argument("--baseline-rust", type=Path, help="same adapter built against a pinned release")
    p.add_argument("--report", type=Path, required=True)
    a = p.parse_args()
    if not 1 <= a.cases <= 100_000 or a.timeout <= 0:
        p.error("cases must be 1..100000 and timeout positive")
    rng = random.Random(a.seed)
    differences, discovery = [], []
    counts = {}

    def compare(lane, cases, actual, expected, exploratory=False):
        if not len(cases) == len(actual) == len(expected):
            raise RuntimeError("comparison count mismatch")
        counts[lane] = len(cases)
        for row, got, want in zip(cases, actual, expected):
            if got != want:
                (discovery if exploratory else differences).append(
                    dict(lane=lane, input=row, actual=got, expected=want)
                )

    alphabet = ["a", "Я", "中", "🦀", "e", "\u0301", "\u200d", "\n"]
    rows = []
    for _ in range(a.cases):
        s = "".join(rng.choices(alphabet, k=rng.randrange(65)))
        offsets = boundaries(s)
        lo, hi = sorted(rng.choices(offsets, k=2))
        rows.append(("utf16", hx(s), lo, hi))
    compare("utf16", rows, run(a.rust, rows, a.timeout), run(a.native, rows, a.timeout))
    # Invalid range policy belongs to Rust's checked API, not TDLib truncate.
    bad = [("utf16", hx("🦀"), 1, 2), ("utf16", hx("a"), 0, 2)]
    compare("utf16-invalid", bad, run(a.rust, bad, a.timeout), ["invalid"] * len(bad))

    ids = [1, (1 << 40) - 1, -1, -999_999_999_999, -1_000_000_000_001]
    ids += [rng.randint(1, (1 << 40) - 1) for _ in range(a.cases)]
    ids += [-rng.randint(1, 999_999_999_999) for _ in range(a.cases)]
    ids += [-10**12 - rng.randint(1, 10**12 - (1 << 31) - 1)
            for _ in range(a.cases)]
    ids += [-10**12 - rng.randint(10**12 + (1 << 31) + 1, 3*10**12 - 1)
            for _ in range(a.cases)]
    rows = [("id", i) for i in ids]
    compare("id", rows, run(a.rust, rows, a.timeout), run(a.native, rows, a.timeout))
    edges = [("id", i) for i in (0, -10**12, -2*10**12, -(1<<63), 1<<40,
                                -2*10**12 + (1<<31), -2*10**12 - (1<<31), -4*10**12)]
    compare("id-outside-common-domain", edges, run(a.rust, edges, a.timeout),
            run(a.native, edges, a.timeout), exploratory=True)
    users = [("user_url", i) for i in ids if i > 0]
    urls = run(a.rust, users, a.timeout)
    compare("user-link", users, run(a.native, [("user_link", u) for u in urls], a.timeout),
            [str(r[1]) for r in users])

    date_cases = [("render_date", hx("🦀 date"), 1_647_531_900, f, mode)
                  for f in ("t", "T", "d", "D", "Dt", "wDT", "r")
                  for mode in ("html", "markdown")]
    markup = run(a.rust, date_cases, a.timeout)
    native = [("entity", m, r[4], "date", r[2], r[3]) for r, m in zip(date_cases, markup)]
    compare("date", date_cases, run(a.native, native, a.timeout),
            [f"{r[1]} 0 7 date-ok" for r in date_cases])

    emoji = [("render_emoji", hx("👍"), "5368324170671202286", mode)
             for mode in ("html", "markdown")]
    markup = run(a.rust, emoji, a.timeout)
    native = [("entity", m, r[3], "emoji") for r, m in zip(emoji, markup)]
    # #141/#154 is an existing known Markdown failure on next; retain raw mismatch.
    compare("custom-emoji", emoji, run(a.native, native, a.timeout),
            [f"{r[1]} 0 2 emoji {r[2]}" for r in emoji])

    commands = [("bot_command", hx(f"cmd_{i}"), hx("Описание 🦀"), flag)
                for i in range(min(a.cases, 1024)) for flag in ("absent", "0", "1")]
    wire = run(a.rust, commands, a.timeout)
    compare("tba-command", commands,
            run(a.native, [("bot_command", w) for w in wire], a.timeout),
            [f"{r[1]} {r[2]} {int(r[3] == '1')}" for r in commands])

    benchmarks = []
    if a.benchmark:
        for unit in ("a", "Я", "🦀", "aЯ🦀"):
            for length in (64, 256, 1024, 4096):
                text = (unit * length)[:length]
                offsets = boundaries(text)
                for n in (1, 8, 64, 256):
                    points = ",".join(map(str, rng.choices(offsets, k=n)))
                    row = ("bench_utf16", hx(text), 100, points)
                    # In-process computation times; discard warm-up sample.
                    samples = []
                    binaries = [a.rust, a.native]
                    if a.baseline_rust:
                        binaries.append(a.baseline_rust)
                    for binary in binaries:
                        results = run(binary, [row] * 6, a.timeout)
                        samples.append([list(map(int, x.split())) for x in results[1:]])
                    checks = {x[1] for group in samples for x in group}
                    if len(checks) != 1:
                        raise RuntimeError(f"benchmark checksum mismatch: {row}")
                    benchmarks.append(dict(alphabet=unit, scalars=length, queries=n,
                                           repetitions=100, rust_ns=[x[0] for x in samples[0]],
                                           native_ns=[x[0] for x in samples[1]],
                                           baseline_ns=[x[0] for x in samples[2]] if a.baseline_rust else None,
                                           checksum=checks.pop()))
    binaries = {"rust": a.rust, "native": a.native}
    if a.baseline_rust:
        binaries["baseline"] = a.baseline_rust
    provenance = {name: {"path": str(path.resolve()),
                         "sha256": hashlib.sha256(path.read_bytes()).hexdigest()}
                  for name, path in binaries.items()}
    a.report.parent.mkdir(parents=True, exist_ok=True)
    a.report.write_text(json.dumps(dict(seed=a.seed, system=platform.platform(), binaries=provenance,
                                       counts=counts, differences=differences,
                                       discovery=discovery, benchmarks=benchmarks),
                                  ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"cases={counts}; differences={len(differences)}; exploratory={len(discovery)}")
    return int(bool(differences))


if __name__ == "__main__":
    raise SystemExit(main())
