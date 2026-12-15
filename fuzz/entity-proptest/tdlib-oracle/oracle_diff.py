#!/usr/bin/env python3
"""Re-check corpus-417.jsonl against a pinned-TDLib render-oracle binary.

Drives the oracle's `--batch primitives` protocol (u32be-framed requests;
see oracle.cc `batch`) with the `entities` op and compares the live
`find_entities` output (kind / UTF-16 offset / UTF-16 length) against the
`tdlib` field stored in corpus-417.jsonl. It also checks the stored
`classification` is `agree` iff the stored `tdlib` and `teloxide_url`
entity multisets are equal.

Comparison is multiplicity-preserving (`collections.Counter` over
`(kind, offset_utf16, length_utf16)` tuples, never sets): a duplicated or
dropped entity is a mismatch even when the underlying sets are equal.

The corpus is validated *before* the oracle is consulted (see
`validate_rows`): an empty corpus, duplicate fixture ids, malformed
records, or unknown classification labels exit nonzero without spawning
the oracle.

This script deliberately has no teloxide-url dependency: the teloxide-url
side of the corpus is frozen evidence from the scratch differential runner
(see corpus-417.README.md) until teloxide-url lands in this tree (#634);
after that, a Rust-side differential can supersede this check in CI.

Usage:
    oracle_diff.py RENDER_ORACLE [--corpus PATH]
    oracle_diff.py --self-test

Exit status is nonzero if validation fails, if any live oracle result
differs from the corpus, or if any stored classification is inconsistent.
"""

import argparse
import collections
import json
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

# Labels present in corpus-417.jsonl, plus `other` (reserved, count 0 in the
# corpus; defined in corpus-417.README.md as "none of the above").
ALLOWED_CLASSIFICATIONS = frozenset(
    {
        "agree",
        "bot_command-recipient-span",
        "cashtag-overreach",
        "ipv6-deliberate-extension",
        "mention-validity-policy",
        "missing-email-kind",
        "other",
    }
)

REQUIRED_FIELDS = ("id", "input", "tdlib", "teloxide_url", "classification")


class CorpusError(ValueError):
    """Corpus validation failure carrying every detected problem."""

    def __init__(self, errors):
        if isinstance(errors, str):
            errors = [errors]
        self.errors = list(errors)
        super().__init__("; ".join(self.errors))


def _is_nonneg_int(value):
    # bool is an int subclass in Python; offsets/lengths must be real ints.
    return isinstance(value, int) and not isinstance(value, bool) and value >= 0


def entity_tuple(entity, context="entity"):
    """Normalize one stored/live entity to a (kind, offset, length) tuple.

    Accepts the corpus dict shape
    ``{"kind": str, "offset_utf16": int, "length_utf16": int}`` and the
    triple shape ``[kind, offset, length]``. Raises `CorpusError` on any
    malformed entry.
    """
    if isinstance(entity, dict):
        missing = [
            key
            for key in ("kind", "offset_utf16", "length_utf16")
            if key not in entity
        ]
        if missing:
            raise CorpusError(f"{context}: missing field(s) {missing} in {entity!r}")
        kind, offset, length = (
            entity["kind"],
            entity["offset_utf16"],
            entity["length_utf16"],
        )
    elif isinstance(entity, (list, tuple)):
        if len(entity) != 3:
            raise CorpusError(
                f"{context}: entity triple must have 3 items "
                f"[kind, offset, length], got {entity!r}"
            )
        kind, offset, length = entity
    else:
        raise CorpusError(
            f"{context}: entity must be an object or [kind, offset, length] "
            f"triple, got {entity!r}"
        )
    if not isinstance(kind, str) or not kind:
        raise CorpusError(f"{context}: kind must be a non-empty str, got {kind!r}")
    if not _is_nonneg_int(offset):
        raise CorpusError(f"{context}: offset must be an int >= 0, got {offset!r}")
    if not _is_nonneg_int(length):
        raise CorpusError(f"{context}: length must be an int >= 0, got {length!r}")
    return (kind, offset, length)


def entity_counter(entities, context="entities"):
    """Multiplicity-preserving Counter over normalized entity tuples."""
    if not isinstance(entities, list):
        raise CorpusError(f"{context}: must be a list of entities, got {entities!r}")
    return collections.Counter(
        entity_tuple(entity, f"{context}[{index}]")
        for index, entity in enumerate(entities)
    )


def validate_rows(rows):
    """Validate corpus records; raise `CorpusError` listing every problem.

    Pure function (no oracle, no I/O) so the self-test can exercise it
    without an oracle binary. Rejects: empty corpus, duplicate fixture
    ids, missing/wrong-typed required fields, malformed entity entries,
    and classification labels outside `ALLOWED_CLASSIFICATIONS`.
    """
    errors = []
    if not rows:
        errors.append("empty corpus: 0 records")
    ids = []
    for index, row in enumerate(rows):
        where = f"record {index + 1}"
        if not isinstance(row, dict):
            errors.append(f"{where}: must be a JSON object, got {row!r}")
            continue
        if isinstance(row.get("id"), str) and row["id"]:
            where = f"record {index + 1} id={row['id']!r}"
            ids.append(row["id"])
        for field in REQUIRED_FIELDS:
            if field not in row:
                errors.append(f"{where}: missing required field {field!r}")
        if "id" in row and (not isinstance(row["id"], str) or not row["id"]):
            errors.append(f"{where}: id must be a non-empty str, got {row['id']!r}")
        if "input" in row and not isinstance(row["input"], str):
            errors.append(f"{where}: input must be a str, got {row['input']!r}")
        if "classification" in row:
            if not isinstance(row["classification"], str):
                errors.append(
                    f"{where}: classification must be a str, "
                    f"got {row['classification']!r}"
                )
            elif row["classification"] not in ALLOWED_CLASSIFICATIONS:
                errors.append(
                    f"{where}: unknown classification "
                    f"{row['classification']!r} (allowed: "
                    f"{', '.join(sorted(ALLOWED_CLASSIFICATIONS))})"
                )
        for field in ("tdlib", "teloxide_url"):
            if field not in row:
                continue
            if not isinstance(row[field], list):
                errors.append(
                    f"{where}: {field} must be a list of entities, "
                    f"got {row[field]!r}"
                )
                continue
            try:
                entity_counter(row[field], f"{where} {field}")
            except CorpusError as exc:
                errors.extend(exc.errors)
    duplicates = sorted(
        case_id for case_id, count in collections.Counter(ids).items() if count > 1
    )
    if duplicates:
        errors.append(f"duplicate fixture id(s): {', '.join(duplicates)}")
    if errors:
        raise CorpusError(errors)


def load_corpus(path):
    """Parse a JSONL corpus file; raise `CorpusError` on read/parse errors."""
    try:
        text = Path(path).read_text(encoding="utf-8")
    except OSError as exc:
        raise CorpusError(f"cannot read corpus {path}: {exc}") from exc
    rows = []
    for lineno, line in enumerate(text.splitlines(), start=1):
        if not line.strip():
            continue
        try:
            rows.append(json.loads(line))
        except json.JSONDecodeError as exc:
            raise CorpusError(f"{path}:{lineno}: invalid JSON: {exc}") from exc
    return rows


def find_mismatches(rows, oracle_fn):
    """Compare each row's stored tdlib entities against `oracle_fn(input)`.

    Multiplicity-preserving: Counter(stored) must equal Counter(live).
    Returns a list of (id, stored_tdlib, live_entities) mismatches.
    Pure apart from whatever `oracle_fn` does, so tests can pass a stub.
    """
    mismatches = []
    for row in rows:
        live = oracle_fn(row["input"])
        if entity_counter(live, "live entities") != entity_counter(
            row["tdlib"], f"{row['id']} tdlib"
        ):
            mismatches.append((row["id"], row["tdlib"], live))
    return mismatches


def inconsistent_classifications(rows):
    """Ids where `agree` disagrees with Counter(tdlib) == Counter(teloxide_url)."""
    inconsistent = []
    for row in rows:
        equal = entity_counter(row["tdlib"], f"{row['id']} tdlib") == entity_counter(
            row["teloxide_url"], f"{row['id']} teloxide_url"
        )
        if (row["classification"] == "agree") != equal:
            inconsistent.append(row["id"])
    return inconsistent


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


def _stub_oracle(mapping):
    """Oracle stand-in for the self-test: input text -> entity list."""

    def oracle_fn(text):
        return [dict(e) if isinstance(e, dict) else list(e) for e in mapping[text]]

    return oracle_fn


def _check(name, condition, failures, detail=""):
    status = "PASS" if condition else "FAIL"
    print(f"self-test {name}: {status}" + (f" ({detail})" if detail and not condition else ""))
    if not condition:
        failures.append(name)


def run_self_test() -> int:
    """Negative controls plus a known-good control, using synthetic corpora.

    Exercises the pure validation/comparison functions (and, for the empty
    corpus, the CLI) with tempfile corpora and a stub oracle; no oracle
    binary is needed. Returns 0 only if every case behaves as expected.
    """
    failures = []
    url = {"kind": "url", "offset_utf16": 4, "length_utf16": 10}

    def row(case_id, tdlib, teloxide_url, classification, text="see https://example.org"):
        return {
            "id": case_id,
            "input": text,
            "tdlib": tdlib,
            "teloxide_url": teloxide_url,
            "classification": classification,
        }

    def validation_fails(rows_or_text, tmpdir, name):
        path = Path(tmpdir) / f"{name}.jsonl"
        if isinstance(rows_or_text, str):
            path.write_text(rows_or_text, encoding="utf-8")
        else:
            path.write_text(
                "".join(json.dumps(r) + "\n" for r in rows_or_text),
                encoding="utf-8",
            )
        try:
            validate_rows(load_corpus(path))
        except CorpusError:
            return True
        return False

    with tempfile.TemporaryDirectory() as tmpdir:
        # Known-good: agree row with a legitimately duplicated entity
        # (multiplicity preserved on both sides), and a diverge row whose
        # teloxide_url side is a [kind, offset, length] triple.
        url_triple = [url["kind"], url["offset_utf16"], url["length_utf16"]]
        good = [
            row("ok_agree", [url, url], [url_triple, url_triple], "agree"),
            row("ok_diverge", [], [["mention", 0, 6]], "mention-validity-policy",
                text="$5 @alice"),
        ]
        try:
            validate_rows(good)
            good_ok = (
                not find_mismatches(
                    good,
                    _stub_oracle(
                        {"see https://example.org": [url, url], "$5 @alice": []}
                    ),
                )
                and not inconsistent_classifications(good)
            )
        except CorpusError as exc:
            good_ok = False
            _check("known-good", False, failures, str(exc))
        _check("known-good", good_ok, failures)

        # (a) Duplicated entity in the tdlib column vs a single live
        # entity: sets are equal, Counters are not -> must FAIL.
        dup_rows = [row("dup_tdlib", [url, url], [url, url], "agree")]
        dup_detected = bool(
            find_mismatches(dup_rows, _stub_oracle({"see https://example.org": [url]}))
        )
        # Same duplication also breaks an `agree` classification whose
        # teloxide_url side has the entity only once.
        dup_class_rows = [row("dup_class", [url, url], [url], "agree")]
        dup_detected = dup_detected and inconsistent_classifications(dup_class_rows) == [
            "dup_class"
        ]
        _check("duplicate-entity-detected", dup_detected, failures)

        # (b) Missing entity: live emits one, stored tdlib has none -> FAIL.
        missing_rows = [row("missing", [], [url], "missing-email-kind")]
        missing_detected = bool(
            find_mismatches(
                missing_rows, _stub_oracle({"see https://example.org": [url]})
            )
        )
        _check("missing-entity-detected", missing_detected, failures)

        # (c) Empty corpus file -> validation FAIL, and the CLI must reject
        # it before ever spawning the (nonexistent) oracle.
        empty_path = Path(tmpdir) / "empty.jsonl"
        empty_path.write_text("", encoding="utf-8")
        empty_detected = validation_fails("", tmpdir, "empty")
        proc = subprocess.run(
            [sys.executable, str(Path(__file__).resolve()),
             "/nonexistent/render-oracle", "--corpus", str(empty_path)],
            capture_output=True, text=True, timeout=30,
        )
        empty_detected = (
            empty_detected
            and proc.returncode != 0
            and "empty corpus" in proc.stderr
        )
        _check("empty-corpus-rejected", empty_detected, failures,
               f"rc={proc.returncode} stderr={proc.stderr.strip()!r}")

        # (d) Duplicate fixture ids -> validation FAIL.
        dup_id_rows = [
            row("same_id", [], [], "agree", text="a"),
            row("same_id", [], [], "agree", text="b"),
        ]
        _check("duplicate-id-rejected",
               validation_fails(dup_id_rows, tmpdir, "dup-id"), failures)

        # (e) Malformed records (missing field, negative offset, unknown
        # classification) -> validation FAIL.
        missing_field = row("bad_missing", [], [], "agree")
        del missing_field["teloxide_url"]
        negative = row(
            "bad_negative",
            [{"kind": "url", "offset_utf16": -1, "length_utf16": 3}],
            [], "agree",
        )
        unknown_label = row("bad_label", [], [], "bogus-label")
        malformed_detected = all(
            validation_fails([bad], tmpdir, f"bad-{index}")
            for index, bad in enumerate([missing_field, negative, unknown_label])
        )
        _check("malformed-rejected", malformed_detected, failures)

    print("SELF-TEST " + ("PASS" if not failures else f"FAIL ({', '.join(failures)})"))
    return 0 if not failures else 1


def main() -> int:
    here = Path(__file__).resolve().parent
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "oracle", nargs="?", help="path to render-oracle binary (not needed for --self-test)"
    )
    parser.add_argument(
        "--corpus",
        default=str(here / "corpus-417.jsonl"),
        help="corpus JSONL (default: corpus-417.jsonl next to this script)",
    )
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="run synthetic negative/positive controls (no oracle binary needed)",
    )
    args = parser.parse_args()

    if args.self_test:
        return run_self_test()
    if not args.oracle:
        parser.error("oracle path is required unless --self-test is given")

    # Validation runs before the oracle is spawned.
    try:
        rows = load_corpus(args.corpus)
        validate_rows(rows)
    except CorpusError as exc:
        for error in exc.errors:
            print(f"CORPUS_INVALID: {error}", file=sys.stderr)
        print("RESULT FAIL")
        return 2

    proc = subprocess.Popen(
        [args.oracle, "--batch", "primitives"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
    )
    try:
        mismatches = find_mismatches(rows, lambda text: live_entities(proc, text))
    finally:
        proc.stdin.close()
        proc.wait(timeout=30)

    inconsistent = inconsistent_classifications(rows)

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
