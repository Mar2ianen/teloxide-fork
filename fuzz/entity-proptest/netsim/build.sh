#!/usr/bin/env bash
# Build the GPL test sidecar separately, without changing either checkout.
set -euo pipefail
if (($# != 2)); then
    echo "Usage: $0 PINNED_MTPROTO_ENGINE_CHECKOUT OUTPUT_BINARY" >&2
    exit 2
fi
pin=f2807beb89bc0d33dd4613a1d6297fa1096f7362
src=$(realpath "$1")
out=$(realpath -m "$2")
here=$(cd -- "$(dirname -- "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
# Export the immutable commit, not mutable checkout contents. Its own lockfile
# and toolchain stay separate from the teloxide test workspace.
git -C "$src" archive "$pin" | tar -xf - -C "$tmp"
mkdir -p "$tmp/crates/mtproto-netsim/examples"
cp "$here/sidecar.rs" "$tmp/crates/mtproto-netsim/examples/teloxide-loopback.rs"
(
    cd -- "$tmp"
    cargo +1.96.1 build --locked --release -p mtproto-netsim \
        --example teloxide-loopback --target-dir "$tmp/target"
)
mkdir -p "$(dirname -- "$out")"
install -m 755 "$tmp/target/release/examples/teloxide-loopback" "$out"
echo "$out"
