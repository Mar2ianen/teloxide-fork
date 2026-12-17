#!/usr/bin/env bash
set -euo pipefail

repo="$(git rev-parse --show-toplevel)"
mkdir -p "$repo/target/tmp"
export TMPDIR="$repo/target/tmp"

list_file="$repo/target/tmp/telorite-core-package-files.txt"
metadata_file="$repo/target/tmp/telorite-core-package-metadata.json"

# telorite-core depends on the workspace-local telorite-url leaf, which is
# published to crates.io before telorite-core at release time but does not
# exist in the index yet, so a plain `cargo package -p telorite-core`
# cannot resolve it. Simulate that publish order: package the leaf, vendor
# the registry dependencies, add the packaged leaf to the vendor directory
# with its archive checksum, and package telorite-core against the vendor
# source replacement. The packaged telorite-core manifest still records
# the version-only telorite-url dependency.
vendor_dir="$repo/target/tmp/vendor"
cargo package --locked --allow-dirty -p telorite-url
rm -rf "$vendor_dir"
cargo vendor --locked "$vendor_dir" >/dev/null
leaf_version="$(
  cargo metadata --locked --no-deps --format-version 1 |
    python3 -c 'import json,sys; m=json.load(sys.stdin); print(next(p["version"] for p in m["packages"] if p["name"] == "telorite-url"))'
)"
leaf_crate="$repo/target/package/telorite-url-$leaf_version.crate"
leaf_dir="$repo/target/package/telorite-url-$leaf_version"
rm -rf "$vendor_dir/telorite-url"
cp -r "$leaf_dir" "$vendor_dir/telorite-url"
rm -f "$vendor_dir/telorite-url/Cargo.lock"
leaf_sha256="$(sha256sum "$leaf_crate" | cut -d' ' -f1)"
printf '{"files":{},"package":"%s"}' "$leaf_sha256" >"$vendor_dir/telorite-url/.cargo-checksum.json"
package_config=(
  --config 'source.crates-io.replace-with="vendored-sources"'
  --config "source.vendored-sources.directory=\"$vendor_dir\""
)

cargo package --locked --allow-dirty -p telorite-core --list "${package_config[@]}" >"$list_file"

if grep -Eq '^(lean|verification|fuzz|target)/' "$list_file"; then
  echo "verification-only files unexpectedly enter the telorite-core package:" >&2
  grep -E '^(lean|verification|fuzz|target)/' "$list_file" >&2
  exit 1
fi

grep -qx 'src/types/utf16_offset.rs' "$list_file"
grep -qx 'benches/utf16_entity_parse.rs' "$list_file"
grep -qx 'benches/utf16_entity_allocations.rs' "$list_file"
grep -qx 'tests/data/utf16_unicode_17_0_0.tsv' "$list_file"
grep -qx 'tests/data/utf16_semantic_seeds.json' "$list_file"
unicode_license_relative='tests/data/UNICODE-LICENSE.txt'
unicode_license_source="$repo/verification/utf16/unicode/17.0.0/LICENSE.txt"
unicode_license_package="$repo/crates/teloxide-core/$unicode_license_relative"
grep -qx "$unicode_license_relative" "$list_file"
if ! cmp -s "$unicode_license_source" "$unicode_license_package"; then
  echo "the packaged Unicode license must exactly match the pinned source notice" >&2
  exit 1
fi

cargo metadata --locked --no-deps --format-version 1 >"$metadata_file"
version="$(
  python3 - "$metadata_file" <<'PY'
import json
import sys

metadata = json.load(open(sys.argv[1], encoding="utf-8"))
packages = [package for package in metadata["packages"] if package["name"] == "telorite-core"]
if len(packages) != 1:
    raise SystemExit(f"expected one telorite-core manifest, got {len(packages)}")
print(packages[0]["version"])
PY
)"

cargo package --locked --allow-dirty -p telorite-core "${package_config[@]}"
archive="$repo/target/package/telorite-core-$version.crate"
test -s "$archive"

python3 - "$archive" "$list_file" "$unicode_license_source" "$unicode_license_relative" <<'PY'
import sys
import tarfile
from pathlib import Path

archive = Path(sys.argv[1])
listed = Path(sys.argv[2]).read_text(encoding="utf-8").splitlines()
license_bytes = Path(sys.argv[3]).read_bytes()
license_relative = sys.argv[4]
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
    license_members = [
        member
        for member in members
        if member.isfile() and member.name.endswith(f"/{license_relative}")
    ]
    if len(license_members) != 1:
        raise SystemExit(
            f"expected one packaged Unicode license, found {len(license_members)}"
        )
    packaged_license = package.extractfile(license_members[0])
    if packaged_license is None or packaged_license.read() != license_bytes:
        raise SystemExit("the crate archive does not contain the pinned Unicode license")
    unpacked = sum(member.size for member in members if member.isfile())

print(
    f"PASS: {len(listed)} listed files; "
    f"archive={archive.stat().st_size} bytes; "
    f"unpacked={unpacked} bytes; "
    "Unicode license is included; Lean/Aeneas/UCD source artifacts are excluded"
)
PY
