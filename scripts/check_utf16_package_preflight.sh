#!/usr/bin/env bash
set -euo pipefail

repo="$(git rev-parse --show-toplevel)"
mkdir -p "$repo/target/tmp"
export TMPDIR="$repo/target/tmp"

list_file="$repo/target/tmp/teloxide-core-package-files.txt"
metadata_file="$repo/target/tmp/teloxide-core-package-metadata.json"

cargo package --locked --allow-dirty -p teloxide-core --list >"$list_file"

if grep -Eq '^(lean|verification|fuzz|target)/' "$list_file"; then
  echo "verification-only files unexpectedly enter the teloxide-core package:" >&2
  grep -E '^(lean|verification|fuzz|target)/' "$list_file" >&2
  exit 1
fi

grep -qx 'src/types/utf16_offset.rs' "$list_file"
grep -qx 'benches/utf16_entity_parse.rs' "$list_file"
grep -qx 'benches/utf16_entity_allocations.rs' "$list_file"
grep -qx 'tests/data/utf16_unicode_17_0_0.tsv' "$list_file"
grep -qx 'tests/data/utf16_semantic_seeds.json' "$list_file"

cargo metadata --locked --no-deps --format-version 1 >"$metadata_file"
version="$(
  python3 - "$metadata_file" <<'PY'
import json
import sys

metadata = json.load(open(sys.argv[1], encoding="utf-8"))
packages = [package for package in metadata["packages"] if package["name"] == "teloxide-core"]
if len(packages) != 1:
    raise SystemExit(f"expected one teloxide-core manifest, got {len(packages)}")
print(packages[0]["version"])
PY
)"

cargo package --locked --allow-dirty -p teloxide-core
archive="$repo/target/package/teloxide-core-$version.crate"
test -s "$archive"

python3 - "$archive" "$list_file" <<'PY'
import sys
import tarfile
from pathlib import Path

archive = Path(sys.argv[1])
listed = Path(sys.argv[2]).read_text(encoding="utf-8").splitlines()
with tarfile.open(archive, "r:gz") as package:
    members = package.getmembers()
    names = [member.name.split("/", 1)[1] for member in members if "/" in member.name]
    unexpected = [
        name
        for name in names
        if name.startswith(("lean/", "verification/", "fuzz/", "target/"))
    ]
    missing = sorted(set(listed) - set(names))
    if unexpected or missing:
        raise SystemExit(
            f"package archive mismatch: unexpected={unexpected!r}, missing={missing!r}"
        )
    unpacked = sum(member.size for member in members if member.isfile())

print(
    f"PASS: {len(listed)} listed files; "
    f"archive={archive.stat().st_size} bytes; "
    f"unpacked={unpacked} bytes; "
    "Lean/Aeneas/UCD source artifacts are excluded"
)
PY
