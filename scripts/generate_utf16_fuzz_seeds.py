#!/usr/bin/env python3
"""Generate reproducible valid-Unicode libFuzzer seeds from semantic fixtures."""

from __future__ import annotations

import argparse
import json
import struct
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
SEMANTIC_FIXTURE = ROOT / "crates/teloxide-core/tests/data/utf16_semantic_seeds.json"
DEFAULT_OUTPUT = ROOT / "fuzz/seeds/message_entity_utf16"


def fuzz_input(codepoints: list[str], index: int) -> bytes:
    scalars = [int(value, 16) for value in codepoints]
    text = b"".join(struct.pack("<I", scalar) for scalar in scalars)
    if len(text) > 0xFFFF:
        raise ValueError("semantic fixture exceeds the u16 split-selector budget")
    utf16_length = sum(1 if scalar <= 0xFFFF else 2 for scalar in scalars)

    entity_specs = [
        (0, utf16_length, index % 9),
        (0, 0, (index + 1) % 9),
        (utf16_length + 1, 1, (index + 2) % 9),
        ((1 << 64) - 1, 1, (index + 3) % 9),
    ]
    prefix_units = 0
    for scalar in scalars:
        if scalar > 0xFFFF:
            entity_specs.append(
                (prefix_units + 1, 1, (index + 4) % 9)
            )
            break
        prefix_units += 1

    entities = b"".join(
        struct.pack("<QQB", offset, length, tag)
        for offset, length, tag in entity_specs
    )
    payload = text + entities
    return bytes([1]) + struct.pack("<H", len(text)) + payload


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output-dir", type=Path, default=DEFAULT_OUTPUT)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()

    fixture = json.loads(SEMANTIC_FIXTURE.read_text(encoding="utf-8"))
    if fixture.get("format_version") != 1 or fixture.get("unicode_version") != "17.0.0":
        raise SystemExit(f"unexpected semantic seed fixture version: {SEMANTIC_FIXTURE}")

    generated = {}
    for index, case in enumerate(fixture["cases"]):
        name = f"unicode17-{case['id']}"
        generated[name] = fuzz_input(case["codepoints"], index)

    if args.check:
        missing = sorted(name for name in generated if not (args.output_dir / name).is_file())
        mismatched = sorted(
            name
            for name, content in generated.items()
            if (args.output_dir / name).is_file()
            and (args.output_dir / name).read_bytes() != content
        )
        if missing or mismatched:
            raise SystemExit(
                f"fuzz semantic seeds are stale; missing={missing!r}, "
                f"mismatched={mismatched!r}"
            )
    else:
        args.output_dir.mkdir(parents=True, exist_ok=True)
        for name, content in generated.items():
            (args.output_dir / name).write_bytes(content)

    total_bytes = sum(map(len, generated.values()))
    action = "verified" if args.check else "wrote"
    print(
        f"{action} {len(generated)} fixed Unicode 17 fuzz seeds "
        f"({total_bytes} input bytes) under {args.output_dir}"
    )


if __name__ == "__main__":
    main()
