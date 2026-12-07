#!/usr/bin/env bash
# Run upstream's own offline baseline, not a Bot API HTTP test.
set -euo pipefail
if (($# != 2)); then
  echo "usage: $0 PINNED_MTPROTO_CHECKOUT OUTPUT_DIR" >&2
  exit 2
fi
repo=$(realpath "$1")
mkdir -p "$2"
out=$(realpath "$2")
[[ $(git -C "$repo" rev-parse HEAD) == f2807beb89bc0d33dd4613a1d6297fa1096f7362 ]]
git -C "$repo" diff --quiet HEAD --
export CARGO_TARGET_DIR="$out/target"
export CARGO_NET_OFFLINE=true
cd "$repo"
cargo +1.96.1 test --offline --locked -p mtproto-engine
cargo +1.96.1 build --offline --locked --release -p mtproto-testserver -p mtproto-bench
"$CARGO_TARGET_DIR/release/mtproto-bench" run --suite weak --repeat 3 --out "$out/report"
