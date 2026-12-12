#!/usr/bin/env bash
# The experimental branch does not modify production crates: materialize a
# separate Cargo workspace and apply the Worker-only adapter there.
set -euo pipefail
probe=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo=$(git -C "$probe" rev-parse --show-toplevel)
tooling="$probe/../.cloudflare-tooling"
overlay="$tooling/teloxide-overlay"
patch="$probe/teloxide-workers.patch"
mkdir -p "$tooling"
exec 9>"$tooling/teloxide-overlay.lock"
flock 9
wanted=$( { git -C "$repo" rev-parse HEAD:crates HEAD:Cargo.toml; sha256sum <"$patch"; } | sha256sum )
if [[ -f "$overlay/.source-stamp" ]] && [[ "$(cat "$overlay/.source-stamp")" = "$wanted" ]]; then
    exit 0
fi
stage=$(mktemp -d "$tooling/teloxide-overlay.XXXXXX")
trap 'rm -rf -- "$stage"' EXIT
git -C "$repo" archive HEAD Cargo.toml crates | tar -xf - -C "$stage"
git init -q "$stage"
git -C "$stage" apply --check "$patch"
git -C "$stage" apply "$patch"
printf '%s\n' "$wanted" >"$stage/.source-stamp"
if [[ -e "$overlay" ]]; then
    test -f "$overlay/.source-stamp"
    rm -rf -- "$overlay"
fi
mv "$stage" "$overlay"
