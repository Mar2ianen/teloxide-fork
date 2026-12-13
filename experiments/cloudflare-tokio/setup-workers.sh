#!/usr/bin/env bash
# Materialize the exact Cloudflare checkout and its ABI-matched tooling.
set -euo pipefail
probe=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
tooling="$probe/../.cloudflare-tooling"
workers="$tooling/workers-rs"
workers_sha=204bdca762779083edd204c647e8fcc91b5f5211
bindgen_sha=c53e7bdca8b9884f0eb4ac06f3dd92bec4266e02
rust=beta-2026-12-05
mkdir -p "$tooling"
if [[ ! -e "$workers" ]]; then
    git init -q "$workers"
    git -C "$workers" remote add origin https://github.com/cloudflare/workers-rs.git
    git -C "$workers" fetch --no-tags --depth=1 origin "$workers_sha"
    git -C "$workers" checkout --detach "$workers_sha"
    git -C "$workers" submodule update --init --depth=1 wasm-bindgen
fi
test "$(git -C "$workers" rev-parse HEAD)" = "$workers_sha"
test "$(git -C "$workers/wasm-bindgen" rev-parse HEAD)" = "$bindgen_sha"
test -z "$(git -C "$workers" status --porcelain --ignore-submodules=none)"
test -z "$(git -C "$workers/wasm-bindgen" status --porcelain)"
# Refuse to use unverified upstream bytes. This patch is experimental and
# only changes target selection; the production lock and Reqwest are untouched.
reqwest="$tooling/reqwest-0.13.5"
reqwest_stamp=$(sha256sum <"$probe/adapt-reqwest.py")
if [[ ! -f "$reqwest/.patch-stamp" ]] || [[ "$(cat "$reqwest/.patch-stamp")" != "$reqwest_stamp" ]]; then
    download=$(mktemp -d "$tooling/reqwest.XXXXXX")
    trap 'rm -rf -- "$download"' EXIT
    curl -fsSL https://static.crates.io/crates/reqwest/reqwest-0.13.5.crate -o "$download/source.crate"
    (cd "$download" && printf '%s  source.crate\n' \
        16a1cfa75cc186dd73d5818e510e042e40927bccc9c236b061cea97e1eb08029 | sha256sum --check)
    tar -xzf "$download/source.crate" -C "$download"
    python3 "$probe/adapt-reqwest.py" "$download/reqwest-0.13.5"
    printf '%s\n' "$reqwest_stamp" >"$download/reqwest-0.13.5/.patch-stamp"
    if [[ -e "$reqwest" ]]; then
        mv "$reqwest" "$download/previous-reqwest"
    fi
    mv "$download/reqwest-0.13.5" "$reqwest"
fi
bash "$probe/prepare-teloxide.sh"
rustup toolchain install "$rust" --profile minimal --target wasm32-unknown-emscripten
rustc "+$rust" -vV | grep -Fx "commit-hash: a9eafdc7106a5e2d17095497c92f01f0de02a1d9"
cargo "+$rust" build --locked --manifest-path "$workers/Cargo.toml" --target-dir "$tooling/host-target" --package worker-build
# This exact wasm-bindgen gitlink does not commit its workspace Cargo.lock.
# Seed the same lock used to build the locally verified CLI.
install -m 0644 "$probe/wasm-bindgen-cli.Cargo.lock" "$workers/wasm-bindgen/Cargo.lock"
cargo "+$rust" build --locked --manifest-path "$workers/wasm-bindgen/Cargo.toml" --target-dir "$tooling/host-target" --package wasm-bindgen-cli --bin wasm-bindgen
# worker-build selects Emscripten 7.0.0 and applies its pinned epoll and DNS patches.
grep -F 'CUR_EMSCRIPTEN_VERSION: &str = "7.0.0"' "$workers/worker-build/src/versions.rs"
