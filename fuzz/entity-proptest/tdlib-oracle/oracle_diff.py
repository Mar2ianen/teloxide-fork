#!/usr/bin/env python3
"""Re-check corpus-417.jsonl against a pinned-TDLib render-oracle binary.

Drives the oracle's `--batch primitives` protocol (u32be-framed requests;
see oracle.cc `batch`) with the `entities` op and compares the live
`find_entities` output (kind / UTF-16 offset / UTF-16 length) against the
`tdlib` field stored in corpus-417.jsonl. It also checks the stored
`classification` is `agree` iff the stored `tdlib` and `teloxide_url`
entity sets are equal.

This script deliberately has no teloxide-url dependency: the teloxide-url
side of the corpus is frozen evidence from the scratch differential runner
(see corpus-417.README.md) until teloxide-url lands in this tree (#634);
after that, a Rust-side differential can supersede this check in CI.

Usage:
    oracle_diff.py RENDER_ORACLE [--corpus PATH]

Exit status is nonzero if any live oracle result differs from the corpus
or any stored classification is inconsistent.
"""

import argparse
import collections
import json
import struct
import subprocess
import sys
from pathlib import Path


def ask(proc, payload: bytes):
    proc.stdin.write(struct.pack(">I", len(payload)) + payload)
    proc.stdin.flush()
    status = proc.stdout.read(1)
    if len(status) != 1:
        raise RuntimeError("oracle closed stream before status byte")
    (size,) = struct.unpack(">I", proc.stdout.read(4))
    body = proc.stdout.read(size)
    if len(body) != size:
        raise RuntimeError("truncated oracle response body")
    return status[0], body.decode("utf-8")


def live_entities(proc, text: str):
    status, out = ask(proc, ("entities\n" + text).encode("utf-8"))
    if status != 0:
        raise RuntimeError(f"oracle status {status} for {text!r}: {out!r}")
    entities = []
    for line in out.splitlines():
        if not line.strip():
            continue
        parts = line.split()
        entities.append(
            {"kind": parts[0], "offset_utf16": int(parts[1]), "length_utf16": int(parts[2])}
        )
    return entities


def as_set(entities):
    return {(e["kind"], e["offset_utf16"], e["length_utf16"]) for e in entities}


def main() -> int:
    here = Path(__file__).resolve().parent
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("oracle", help="path to render-oracle binary")
    parser.add_argument(
        "--corpus",
        default=str(here / "corpus-417.jsonl"),
        help="corpus JSONL (default: corpus-417.jsonl next to this script)",
    )
    args = parser.parse_args()

    rows = [
        json.loads(line)
        for line in Path(args.corpus).read_text(encoding="utf-8").splitlines()
        if line.strip()
    ]

    proc = subprocess.Popen(
        [args.oracle, "--batch", "primitives"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
    )
    mismatches = []
    try:
        for row in rows:
            live = live_entities(proc, row["input"])
            if as_set(live) != as_set(row["tdlib"]):
                mismatches.append((row["id"], row["tdlib"], live))
    finally:
        proc.stdin.close()
        proc.wait(timeout=30)

    inconsistent = [
        row["id"]
        for row in rows
        if (row["classification"] == "agree")
        != (as_set(row["tdlib"]) == as_set(row["teloxide_url"]))
    ]

    counts = collections.Counter(r["classification"] for r in rows)
    print(f"corpus={args.corpus} total={len(rows)}")
    print("classifications=" + " ".join(f"{k}={v}" for k, v in sorted(counts.items())))
    print(f"oracle_matches_corpus={len(rows) - len(mismatches)}/{len(rows)}")
    for case_id, expected, live in mismatches:
        print(f"MISMATCH id={case_id} corpus_tdlib={expected} live={live}")
    if inconsistent:
        print(f"CLASSIFICATION_INCONSISTENT={inconsistent}")
    ok = not mismatches and not inconsistent
    print("RESULT " + ("PASS" if ok else "FAIL"))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
