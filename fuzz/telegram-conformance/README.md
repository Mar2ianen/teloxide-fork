# Offline Telegram conformance prototype

Part of #174–#178. Independent from active #156; reuses its native TDLib build,
not its working branch. No production dependency, workflow or proof change.
This is a draft handoff, not a passing conformance claim.

Pins:
- TDLib f10611ee1f03f91ddae8185483a1ccfd3d664668
- Bot API Server 10.5 5df614c91dab8662cfbb24a501ec89949fdcfebb (same TDLib submodule)
- Optional separate transport research: TelegramMessenger/mtproto-engine
  f2807beb89bc0d33dd4613a1d6297fa1096f7362 (GPL-2.0-or-later; Rust 1.96.1).

## Run

Use the verified #156 native build from a clean Git checkout of pinned TDLib
(configured with Release and generated API targets; not an arbitrary CMake
directory). Obtain the two upstream checkouts separately, without credentials.
Run from this directory:

```sh
# Candidate isolated lockfile seeded from #156; verify it at MSRV.
cargo +1.85.1 test --locked
cargo +1.85.1 build --release --locked
bash native/build.sh /path/td /path/telegram-bot-api /path/td-build native-build
python3 run.py --rust target/release/telegram-conformance \
  --native native-build/oracle --report reports/smoke.json
```

Add --benchmark to collect raw UTF-16 workload samples. Use the same input seed,
toolchain, CPU affinity and compiler settings on each candidate/release checkout.
Record actual compiler versions and baseline SHA alongside the JSON. The report
includes executable SHA-256 fingerprints and raw timings. Optionally supply
--baseline-rust with the same adapter built against a pinned historical release
(if the release has the required public API). Benchmark
includes Rust map construction once per workload and TDLib scans for the same
endpoints, excludes IPC and input parsing, validates result checksums. No
allocation instrumentation yet. No speedup claim.

The TBA adapter extracts the exact pinned get_bot_command function into a minimal
declaration context using upstream TD API and JSON types. It is not a full
server, nor does that conversion function validate all command-name restrictions.
Missing is_ephemeral and explicit false normalize to the same server bool;
the Rust serialized input is retained in the two-stage protocol. Extend only
after checking the conversion seam. Permissions, media, keyboard, multipart
and full entity JSON remain follow-ups within #178.

UTF-16 uses TDLib only on valid scalar boundaries. Invalid offset rejection is
a separate Rust contract. ID sentinel/secret/future differences are reported
separately rather than equated with supported Bot API IDs. Date/time and emoji
compare actual Renderer output with official parser results including text,
range and semantic payload. Existing #141/#154 may make the initial run fail;
do not weaken comparisons to green the suite. All differences are recorded,
but the seeded generator does not yet shrink; integrate with the #156
Proptest corpus after it lands. Full MessageEntityRef checked/lossy, message URL,
large Unicode corpus, rich-text frontends and additional primitives remain open.

## MTProto transport lane (separate process)

Official https://github.com/TelegramMessenger/mtproto-engine contains
mtproto-testserver, mtproto-netsim and mtproto-bench. These are NOT a Bot API HTTP
server. Do not send Teloxide HTTP directly to an MTProto endpoint. Use the
upstream repository and its own toolchain/license as a separate executable.
First reproduce its upstream offline baseline:

```sh
bash mtproto/run-offline.sh /path/mtproto-engine /path/transport-report
```

The launcher requires a clean pinned checkout, installed Rust 1.96.1 and
prefetched dependencies (Cargo offline). Do not use --real or live probes. Compare scenario semantics, not raw MTProto
latency against a Bot API request. For Teloxide, a separate local HTTP fixture
or Bot API server bridge is required to exercise reconnect, backpressure,
timeout, ambiguous send outcome and polling recovery under matching seeded
conditions. No claim that this bridge exists yet; no GPL code is copied or linked.

## Validation state

The isolated lockfile is derived mechanically from the known #156 lockfile;
Cargo acceptance is unverified. Rust/C++ compile, lock verification, native linking, official oracle execution,
historical release replay, allocation counters and formal gate: NOT RUN.
No existing test weakened. Review exact diff and fix any build issues before
enabling CI. The generated inputs are synthetic and bounded; no live Telegram.
