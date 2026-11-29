#!/usr/bin/env python3
"""Fetch pinned Unicode 17 inputs and generate scalar-boundary test sequences."""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
import tomllib
from collections import defaultdict
from pathlib import Path
from typing import TypeVar
from urllib.request import urlopen


ROOT = Path(__file__).resolve().parents[1]
DATASET = ROOT / "verification/utf16/unicode/17.0.0"
SOURCES = DATASET / "sources.toml"
DEFAULT_DOWNLOAD_DIR = ROOT / "target/utf16-unicode-17.0.0/source"
DEFAULT_OUTPUT = ROOT / "crates/teloxide-core/tests/data/utf16_unicode_17_0_0.tsv"
DEFAULT_SEMANTIC_OUTPUT = (
    ROOT / "crates/teloxide-core/tests/data/utf16_semantic_seeds.json"
)
MAX_CODE_POINT = 0x10FFFF
SURROGATE_START = 0xD800
SURROGATE_END = 0xDFFF
MAX_NORMALIZATION_VECTORS_PER_COLUMN = 256
MAX_BIDI_VECTORS = 512
MAX_EMOJI_VECTORS_PER_STATUS = 256
Record = TypeVar("Record")


def fail(message: str) -> None:
    raise SystemExit(f"UTF-16 Unicode fixture generator: {message}")


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def parse_range(value: str) -> tuple[int, int]:
    ends = value.strip().split("..")
    start = int(ends[0], 16)
    end = int(ends[-1], 16)
    if start > end or end > MAX_CODE_POINT:
        fail(f"invalid code point range {value!r}")
    return start, end


def parse_hex_sequence(value: str) -> tuple[int, ...]:
    return tuple(int(token, 16) for token in value.split())


def is_scalar(code_point: int) -> bool:
    return (
        0 <= code_point <= MAX_CODE_POINT
        and not SURROGATE_START <= code_point <= SURROGATE_END
    )


def distributed(values: set[int], limit: int) -> list[int]:
    ordered = sorted(cp for cp in values if is_scalar(cp))
    if len(ordered) <= limit:
        return ordered
    if limit == 1:
        return [ordered[len(ordered) // 2]]
    indexes = {
        round(index * (len(ordered) - 1) / (limit - 1)) for index in range(limit)
    }
    return [ordered[index] for index in sorted(indexes)]


def sample_records(records: list[Record], limit: int) -> list[Record]:
    if len(records) <= limit:
        return records
    if limit == 1:
        return [records[len(records) // 2]]
    indexes = {
        round(index * (len(records) - 1) / (limit - 1)) for index in range(limit)
    }
    return [records[index] for index in sorted(indexes)]


def download_sources(download_dir: Path, entries: list[dict]) -> dict[str, bytes]:
    download_dir.mkdir(parents=True, exist_ok=True)
    sources: dict[str, bytes] = {}
    for entry in entries:
        name = entry["name"]
        destination = download_dir / name
        if destination.exists():
            data = destination.read_bytes()
        else:
            with urlopen(entry["url"], timeout=90) as response:
                data = response.read()
            destination.write_bytes(data)
        actual = sha256(data)
        if actual != entry["sha256"]:
            fail(
                f"{name} SHA-256 mismatch: expected {entry['sha256']}, "
                f"found {actual}"
            )
        sources[name] = data
        print(f"verified {name}: {len(data)} bytes sha256:{actual}")
    return sources


def script_candidates(text: str, limit: int = 12) -> dict[str, set[int]]:
    ranges: dict[str, set[int]] = defaultdict(set)
    for line in text.splitlines():
        content = line.split("#", 1)[0].strip()
        if not content or ";" not in content:
            continue
        code_range, script = (part.strip() for part in content.split(";", 1))
        start, end = parse_range(code_range)
        ranges[script].update((start, (start + end) // 2, end))
    return {script: set(distributed(points, limit)) for script, points in ranges.items()}


def script_extension_candidates(text: str, limit: int = 12) -> dict[str, set[int]]:
    ranges: dict[str, set[int]] = defaultdict(set)
    for line in text.splitlines():
        content = line.split("#", 1)[0].strip()
        if not content or ";" not in content:
            continue
        code_range, scripts = (part.strip() for part in content.split(";", 1))
        start, end = parse_range(code_range)
        for script in scripts.split():
            ranges[script].update((start, (start + end) // 2, end))
    return {
        script: set(distributed(points, limit)) for script, points in ranges.items()
    }


def unicode_categories(text: str, limit: int = 12) -> dict[str, set[int]]:
    points: dict[str, set[int]] = defaultdict(set)
    assigned_ranges: list[tuple[int, int]] = []
    pending_range: tuple[int, str] | None = None

    for line_number, line in enumerate(text.splitlines(), 1):
        fields = line.split(";")
        if len(fields) < 3:
            fail(f"UnicodeData.txt:{line_number}: malformed record")
        code_point = int(fields[0], 16)
        name, category = fields[1], fields[2]
        if name.endswith(", First>"):
            if pending_range is not None:
                fail(f"UnicodeData.txt:{line_number}: nested First range")
            pending_range = (code_point, category)
            continue
        if name.endswith(", Last>"):
            if pending_range is None or pending_range[1] != category:
                fail(f"UnicodeData.txt:{line_number}: unmatched Last range")
            start = pending_range[0]
            pending_range = None
            assigned_ranges.append((start, code_point))
            points[category].update((start, (start + code_point) // 2, code_point))
            continue
        assigned_ranges.append((code_point, code_point))
        points[category].add(code_point)

    if pending_range is not None:
        fail("UnicodeData.txt ended inside a First/Last range")

    # UnicodeData omits unassigned code points; enumerate the scalar gaps so
    # the generated Cn representatives are from the pinned UCD, not Python's
    # or Rust's potentially different Unicode version.
    assigned_ranges.sort()
    merged: list[list[int]] = []
    for start, end in assigned_ranges:
        if merged and start <= merged[-1][1] + 1:
            merged[-1][1] = max(merged[-1][1], end)
        else:
            merged.append([start, end])
    gaps: set[int] = set()
    cursor = 0
    for start, end in merged:
        if cursor < start:
            gaps.update((cursor, (cursor + start - 1) // 2, start - 1))
        cursor = max(cursor, end + 1)
    if cursor <= MAX_CODE_POINT:
        gaps.update((cursor, (cursor + MAX_CODE_POINT) // 2, MAX_CODE_POINT))
    points["Cn"].update(cp for cp in gaps if is_scalar(cp))

    return {
        category: set(distributed(cps, limit))
        for category, cps in points.items()
    }


def parse_grapheme_vectors(text: str) -> list[tuple[int, ...]]:
    cases = []
    for line in text.splitlines():
        content = line.split("#", 1)[0].strip()
        if not content:
            continue
        cps = tuple(
            int(token, 16) for token in content.split() if token not in {"÷", "×"}
        )
        if cps:
            cases.append(cps)
    return cases


def parse_normalization_vectors(text: str) -> list[tuple[str, tuple[int, ...]]]:
    by_column: dict[str, list[tuple[str, tuple[int, ...]]]] = defaultdict(list)
    for line_number, line in enumerate(text.splitlines(), 1):
        content = line.split("#", 1)[0].strip()
        if ";" not in content:
            continue
        fields = [field.strip() for field in content.split(";")]
        if len(fields) < 5:
            fail(f"NormalizationTest.txt:{line_number}: expected five columns")
        for column, value in enumerate(fields[:5], 1):
            cps = parse_hex_sequence(value)
            if cps:
                category = f"normalization:c{column}"
                by_column[category].append((category, cps))
    return [
        case
        for category in sorted(by_column)
        for case in sample_records(
            by_column[category], MAX_NORMALIZATION_VECTORS_PER_COLUMN
        )
    ]


def parse_bidi_vectors(text: str) -> list[tuple[int, ...]]:
    cases = []
    for line in text.splitlines():
        content = line.split("#", 1)[0].strip()
        if not content or ";" not in content:
            continue
        cps = parse_hex_sequence(content.split(";", 1)[0])
        if cps:
            cases.append(cps)
    return sample_records(cases, MAX_BIDI_VECTORS)


def parse_emoji_vectors(text: str) -> list[tuple[str, tuple[int, ...]]]:
    by_status: dict[str, list[tuple[str, tuple[int, ...]]]] = defaultdict(list)
    for line_number, line in enumerate(text.splitlines(), 1):
        content = line.split("#", 1)[0].strip()
        if not content or ";" not in content:
            continue
        sequence, status = (part.strip() for part in content.split(";", 1))
        cps = parse_hex_sequence(sequence)
        if not cps:
            fail(f"emoji-test.txt:{line_number}: empty emoji sequence")
        by_status[status].append((f"emoji:{status}", cps))
    return [
        case
        for status in sorted(by_status)
        for case in sample_records(
            by_status[status], MAX_EMOJI_VECTORS_PER_STATUS
        )
    ]


def explicit_semantic_vectors() -> list[tuple[str, tuple[int, ...]]]:
    return [
        ("semantic:latin-cyrillic-combining", (0x0041, 0x0436, 0x0301)),
        ("semantic:hebrew-niqqud", (0x05D0, 0x05B7, 0x05D1, 0x05B4)),
        ("semantic:arabic-harakat", (0x0628, 0x064E, 0x062A, 0x0651)),
        ("semantic:cjk-bmp-extension", (0x4E2D, 0x9AD9, 0x20000)),
        ("semantic:japanese", (0x3042, 0x30AB, 0x30BF, 0x30AB, 0x306A)),
        ("semantic:hangul-jamo", (0x1100, 0x1161, 0x11A8, 0xAC01)),
        ("semantic:bengali", (0x0995, 0x09BF, 0x09CD, 0x09B7)),
        ("semantic:devanagari", (0x0915, 0x093F, 0x094D, 0x0937)),
        ("semantic:gujarati", (0x0A95, 0x0ABF, 0x0ACD, 0x0AB7)),
        ("semantic:kannada", (0x0C95, 0x0CBF, 0x0CCD, 0x0CB7)),
        ("semantic:malayalam", (0x0D15, 0x0D3F, 0x0D4D, 0x0D37)),
        ("semantic:tamil", (0x0BA4, 0x0BBF, 0x0BCD, 0x0BB0)),
        ("semantic:thai", (0x0E01, 0x0E48, 0x0E33)),
        ("semantic:telugu", (0x0C15, 0x0C3F, 0x0C4D, 0x0C37)),
        ("semantic:combining-stack", (0x0061, 0x0301, 0x0327, 0x1AB0)),
        ("semantic:nfc", (0x00E9,)),
        ("semantic:nfd", (0x0065, 0x0301)),
        ("semantic:variation-selector", (0x2764, 0xFE0F)),
        ("semantic:zwj", (0x1F469, 0x200D, 0x1F4BB)),
        ("semantic:zwnj", (0x0915, 0x200C, 0x0937)),
        ("semantic:emoji-modifier", (0x1F44D, 0x1F3FD)),
        ("semantic:flag", (0x1F1FA, 0x1F1F8)),
        ("semantic:keycap", (0x0031, 0xFE0F, 0x20E3)),
        ("semantic:emoji-tag", (0x1F3F4, 0xE0067, 0xE0062, 0xE007F)),
        ("semantic:supplementary-math", (0x1D538, 0x1D56B)),
        ("semantic:private-use", (0xE000, 0xF0000, 0x100000)),
        ("semantic:noncharacters", (0xFDD0, 0xFDEF, 0xFFFE, 0xFFFF, 0x10FFFF)),
        ("semantic:controls", (0x0000, 0xFEFF, 0x200B, 0x200C, 0x200D)),
        ("semantic:bidi-controls", (0x2066, 0x05D0, 0x202E, 0x0061, 0x2069)),
        ("semantic:cr-lf", (0x000D, 0x000A, 0x000D, 0x000A)),
        ("semantic:rtl-ltr-mix", (0x05D0, 0x05B7, 0x0020, 0x0628, 0x064E, 0x0041)),
    ]


def archive_vectors(path: Path) -> list[tuple[str, tuple[int, ...]]]:
    data = json.loads(path.read_text(encoding="utf-8"))
    if data.get("format_version") != 1:
        fail(f"unsupported archive fixture version in {path}")
    cases = []
    for case in data.get("cases", []):
        listed = case.get("codepoints")
        cps = (
            tuple(int(item.removeprefix("U+"), 16) for item in listed)
            if listed is not None
            else tuple(ord(character) for character in case["text"])
        )
        cases.append((f"archive:{case['id']}", cps))
    return cases


def generate(
    sources: dict[str, bytes],
) -> tuple[bytes, bytes, dict[str, int]]:
    records: set[tuple[str, tuple[int, ...]]] = set()

    def add(category: str, cps: tuple[int, ...] | list[int]) -> None:
        sequence = tuple(cps)
        if sequence and all(is_scalar(cp) for cp in sequence):
            records.add((category, sequence))

    scripts = script_candidates(sources["Scripts.txt"].decode("utf-8"))
    for script, cps in scripts.items():
        for cp in cps:
            add(f"script:{script}", (cp,))

    extensions = script_extension_candidates(
        sources["ScriptExtensions.txt"].decode("utf-8")
    )
    for script, cps in extensions.items():
        for cp in cps:
            add(f"script-extension:{script}", (cp,))

    categories = unicode_categories(sources["UnicodeData.txt"].decode("utf-8"))
    for category, cps in categories.items():
        for cp in cps:
            add(f"general-category:{category}", (cp,))

    graphemes = parse_grapheme_vectors(
        sources["GraphemeBreakTest.txt"].decode("utf-8")
    )
    for case in graphemes:
        add("grapheme-break-vector", case)

    normalizations = parse_normalization_vectors(
        sources["NormalizationTest.txt"].decode("utf-8")
    )
    for category, case in normalizations:
        add(category, case)

    bidi = parse_bidi_vectors(sources["BidiCharacterTest.txt"].decode("utf-8"))
    for case in bidi:
        add("bidi-character-vector", case)

    emoji = parse_emoji_vectors(sources["emoji-test.txt"].decode("utf-8"))
    for category, case in emoji:
        add(category, case)

    archive = archive_vectors(DATASET / "archive-smoke.json")
    for category, case in archive:
        add(category, case)

    records_sorted = sorted(records, key=lambda item: (item[0], item[1]))
    lines = [
        "# unicode=17.0.0 emoji=17.0 sources-sha256-verified\n",
        "# columns: category<TAB>space-separated uppercase code points\n",
    ]
    for category, cps in records_sorted:
        encoded = " ".join(f"{cp:04X}" for cp in cps)
        lines.append(f"{category}\t{encoded}\n")

    semantic_cases = [
        {
            "id": category.removeprefix("semantic:"),
            "codepoints": [f"{code_point:04X}" for code_point in codepoints],
        }
        for category, codepoints in explicit_semantic_vectors()
    ]
    semantic_data = {
        "format_version": 1,
        "unicode_version": "17.0.0",
        "note": (
            "Fixed semantic regressions kept outside the coverage-minimized "
            "fuzz corpus; codepoints are authoritative."
        ),
        "cases": semantic_cases,
    }
    semantic_bytes = (
        json.dumps(semantic_data, ensure_ascii=True, indent=2) + "\n"
    ).encode("utf-8")

    source_counts = {
        "script_property_names": len(scripts),
        "script_extension_names": len(extensions),
        "general_categories": len(categories),
        "grapheme_vectors": len(graphemes),
        "normalization_vectors_selected": len(normalizations),
        "bidi_vectors_selected": len(bidi),
        "emoji_vectors_selected": len(emoji),
        "archive_smoke_vectors": len(archive),
        "fixed_semantic_vectors": len(semantic_cases),
        "unique_cases": len(records_sorted),
    }
    return "".join(lines).encode("utf-8"), semantic_bytes, source_counts


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--source-dir", type=Path, default=DEFAULT_DOWNLOAD_DIR,
        help="download/cache directory for pinned Unicode sources",
    )
    parser.add_argument("--output", type=Path, default=DEFAULT_OUTPUT)
    parser.add_argument(
        "--semantic-output", type=Path, default=DEFAULT_SEMANTIC_OUTPUT
    )
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()

    try:
        source_manifest = tomllib.loads(SOURCES.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError) as error:
        fail(f"cannot read source manifest: {error}")
    expected_version = source_manifest.get("unicode_version")
    if expected_version != "17.0.0" or source_manifest.get("emoji_version") != "17.0":
        fail(f"unexpected data versions in {SOURCES}")

    sources = download_sources(args.source_dir, source_manifest.get("file", []))
    generated, semantic_generated, counts = generate(sources)
    if args.check:
        for path, expected in (
            (args.output, generated),
            (args.semantic_output, semantic_generated),
        ):
            try:
                existing = path.read_bytes()
            except OSError as error:
                fail(f"cannot read checked-in fixture {path}: {error}")
            if existing != expected:
                fail(f"{path} is stale; rerun the generator and review the diff")
    else:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_bytes(generated)
        args.semantic_output.parent.mkdir(parents=True, exist_ok=True)
        args.semantic_output.write_bytes(semantic_generated)

    action = "matches" if args.check else "wrote"
    print(
        f"{action} {args.output}: "
        f"{counts['unique_cases']} unique Unicode source sequences"
    )
    print(
        f"{action} {args.semantic_output}: "
        f"{counts['fixed_semantic_vectors']} fixed semantic sequences"
    )
    for name, count in counts.items():
        print(f"{name}={count}")
    print(f"fixture_sha256={sha256(generated)}")


if __name__ == "__main__":
    main()
