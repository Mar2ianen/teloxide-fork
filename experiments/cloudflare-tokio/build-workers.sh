#!/usr/bin/env bash
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")"
bash prepare-teloxide.sh
tooling=$(cd ../.cloudflare-tooling && pwd)
export RUSTUP_TOOLCHAIN="${TELORITE_RUST_TOOLCHAIN:-beta-2026-12-05}"
export WASM_BINDGEN_BIN="${WASM_BINDGEN_BIN:-$tooling/host-target/debug/wasm-bindgen}"
worker_build="${WORKER_BUILD_BIN:-$tooling/host-target/debug/worker-build}"
rustc -vV | grep -Fx "commit-hash: a9eafdc7106a5e2d17095497c92f01f0de02a1d9"
lock_before=$(sha256sum Cargo.lock)
"$worker_build" --emscripten --release -- --locked
test "$lock_before" = "$(sha256sum Cargo.lock)"
