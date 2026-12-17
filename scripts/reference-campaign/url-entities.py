#!/usr/bin/env python3
"""Compare bounded synthetic URL/entity text with the pinned TDLib oracle.

This lane compares supported detector kinds, including UTF-16 spans and
multiplicity. It does not compare the Telegram typed route parser (covered by
the documented-route Rust tests), issue HTTP requests or resolve any names.
"""

import argparse
from collections import Counter
import hashlib
import io
import json
from pathlib import Path
import random
import struct
import subprocess
import sys


SHARED_KINDS = frozenset({"url", "email", "mention", "hashtag", "cashtag", "bot_command"})
PREFIXES = ("", "Read ", "😀 ", "👩‍🔬 ", "метка: ", "漢字\n", "résumé ", "e\u0301 ")
SEPARATORS = (" ", " | ", "; ", "\n", " — ")
SUFFIXES = ("", ".", ", спасибо", "! ok", " ; next", "\nend")
TDLIB_REV = "f10611ee1f03f91ddae8185483a1ccfd3d664668"


def rows(count, seed):
    rng = random.Random(seed)
    for i in range(count):
        targets = [
            f"https://example.org/docs/{i}?view=full&lang=en",
            f"docs.example.com/path/{i}",
            f"https://пример.рф/a/{i}",
            f"https://t.me/sample_chan/{i + 1}?comment=5",
            f"tg://resolve?domain=sample_chan&post={i + 1}",
            f"sample{i}@example.org",
            "@sample_bot",
            "/help@sample_bot",
            "#телеграм",
            "$USD",
        ]
        first = targets[i % len(targets)]
        second = rng.choice(targets)
        wrap = rng.choice(("", "()", "[]"))
        if wrap:
            first = wrap[0] + first + wrap[1]
        text = rng.choice(PREFIXES) + first + rng.choice(SEPARATORS) + second + rng.choice(SUFFIXES)
        yield {"id": f"case-{i:06d}", "input": text}


def frame(text):
    body = ("entities\n" + text).encode("utf-8")
    return struct.pack(">I", len(body)) + body


def tdlib_row(stream):
    header = stream.read(5)
    if len(header) != 5:
        raise ValueError("truncated TDLib response header")
    status, length = struct.unpack(">BI", header)
    if length > 16_384:
        raise ValueError("oversized TDLib response for the bounded corpus")
    body = stream.read(length)
    if len(body) != length:
        raise ValueError("truncated TDLib response body")
    if status != 0:
        raise ValueError(f"TDLib status {status}: {body.decode('utf-8', errors='replace')!r}")
    entities = []
    for line in body.decode("utf-8").splitlines():
        kind, offset, span, *_ = line.split()
        entities.append((kind, int(offset), int(span)))
    return entities


def candidate_row(text_line, case):
    actual = json.loads(text_line)
    if actual["id"] != case["id"] or actual["input"] != case["input"]:
        raise ValueError("candidate output reordered or altered the corpus")
    return [(e["kind"], e["offset_utf16"], e["length_utf16"]) for e in actual["entities"]]


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def write_json(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def execute(command, raw_input, out_dir, role, timeout):
    with (out_dir / f"{role}.stderr").open("wb") as err:
        return subprocess.run(
            command, input=raw_input, stdout=subprocess.PIPE, stderr=err, check=True, timeout=timeout
        ).stdout


def compare(case, tdlib, candidate):
    # The chosen corpus is only meant to produce shared kinds. If that
    # changes, review the corpus rather than filtering mismatches away.
    for implementation, entities in (("TDLib", tdlib), ("candidate", candidate)):
        utf16_len = len(case["input"].encode("utf-16-le")) // 2
        for kind, offset, span in entities:
            if (
                kind not in SHARED_KINDS
                or type(offset) is not int
                or type(span) is not int
                or offset < 0
                or span <= 0
                or offset + span > utf16_len
            ):
                raise ValueError(f"{case['id']}: {implementation} outside shared contract: {entities!r}")
    return Counter(tdlib) == Counter(candidate)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", required=True, type=Path)
    parser.add_argument("--oracle", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--cases", required=True, type=int)
    parser.add_argument("--seed", required=True, type=int)
    parser.add_argument("--timeout", type=int, default=180)
    args = parser.parse_args()
    if not (1 <= args.cases <= 100_000 and 0 <= args.seed < 2**64 and 1 <= args.timeout <= 3600):
        parser.error("require 1..100000 cases, a u64 seed, and a 1..3600 second timeout")

    args.out.mkdir(parents=True, exist_ok=True)
    if any(args.out.iterdir()):
        parser.error("--out must be a new or empty directory (a rerun must not overwrite evidence)")
    candidate = args.candidate.resolve()
    oracle = args.oracle.resolve()
    corpus = list(rows(args.cases, args.seed))
    jsonl = "".join(json.dumps(case, ensure_ascii=False) + "\n" for case in corpus).encode("utf-8")
    (args.out / "corpus.jsonl").write_bytes(jsonl)
    write_json(args.out / "manifest.json", {
        "cases": args.cases, "seed": args.seed, "tdlib_source_pin": TDLIB_REV,
        "oracle_sha256": sha256(oracle), "candidate_sha256": sha256(candidate),
        "corpus_sha256": hashlib.sha256(jsonl).hexdigest(),
        "contract": sorted(SHARED_KINDS),
        "scope": "plain-text detection only; excludes typed routes and intentional unsupported kinds",
    })

    candidate_out = execute([candidate], jsonl, args.out, "candidate", args.timeout)
    candidate_lines = candidate_out.decode("utf-8").split("\n")[:-1]
    if len(candidate_lines) != args.cases or not candidate_out.endswith(b"\n"):
        raise ValueError("candidate output row count or framing disagrees with corpus")
    oracle_out = execute(
        [oracle, "--batch", "primitives"], b"".join(frame(c["input"]) for c in corpus),
        args.out, "tdlib", args.timeout,
    )
    stream = io.BytesIO(oracle_out)
    failures = 0
    for case, candidate_line in zip(corpus, candidate_lines, strict=True):
        expected = tdlib_row(stream)
        actual = candidate_row(candidate_line, case)
        if not compare(case, expected, actual):
            failures += 1
            if failures == 1:
                write_json(args.out / "first-mismatch.json", {
                    **case, "tdlib": expected, "candidate": actual,
                })
    if stream.read(1):
        raise ValueError("extra TDLib output after corpus end")
    write_json(args.out / "summary.json", {
        "total": args.cases, "agree": args.cases - failures, "disagree": failures,
    })
    print(f"TDLib URL/entity parity: {args.cases - failures}/{args.cases} (seed {args.seed})")
    return int(failures != 0)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, KeyError, subprocess.SubprocessError) as err:
        print(f"URL/entity campaign failed: {err}", file=sys.stderr)
        sys.exit(2)
