# Experimental Cloudflare Tokio WASM control

This is a non-production Worker using the actual Teloxide facade, Bot,
Telegram update types, command macro, Rich renderer and dptree. It builds
the workspace crates directly with their opt-in `workers` feature.
Cloudflare dependency patches stay in this example. Native defaults
and the root Tokio/Reqwest dependency sources remain unchanged. The Worker runs single-threaded;
the native runtime control uses unpatched registry Tokio, with explicit
`multi-thread` opt-in. No Rayon dependency in the Worker.

## Reproduce

From this directory on Linux with Git, Rustup, Node 24.24.0, a native C
toolchain and network access to public dependencies:

```sh
bash setup-workers.sh
bash build-workers.sh
npm ci --ignore-scripts --no-audit --no-fund
node probe-workerd.cjs
node probe-sqlite.cjs
node probe-durable-storage.cjs build/index.js
TMPDIR=$PWD/../../target/tmp node probe-components.cjs build/index.js
# Separate, optional external network checks against example.com:
node probe-workerd.cjs build/index.js --live-network
```

The default run executes the WASM in real local workerd (Miniflare); its
outbound Fetch barrier and Bot API wire recorder are fixtures, not a live
Telegram bot. The SQLite test uses an actual SQLite-backed Durable Object
and restarts workerd against the same local state. The experimental CI
publishes the generated Worker bundle and its evidence JSON files. `--live-network` replaces that barrier with a real, fixed public
HTTPS destination and also runs the raw Tokio TCP probe. It does not need
or send a bot token. The live checks exercise host TLS, not Rustls or
Reqwest TLS. Do not deploy the fixture entrypoint to a production account;
its outbound Bot API URL and token are deliberately synthetic.

Native and plain WASM controls:

```sh
rustup toolchain install beta-2026-12-05 --profile minimal --target wasm32-unknown-unknown
cargo +beta-2026-12-05 run --locked --manifest-path native/Cargo.toml
cargo +beta-2026-12-05 run --locked --manifest-path native/Cargo.toml --features multi-thread
cargo +beta-2026-12-05 build --locked --manifest-path plain/Cargo.toml --target wasm32-unknown-unknown --release
node plain/probe.cjs plain/target/wasm32-unknown-unknown/release/telorite_plain_wasm_control.wasm
cargo +beta-2026-12-05 build --locked --manifest-path plain/Cargo.toml --target wasm32-unknown-unknown --release --features auth
node plain/probe.cjs plain/target/wasm32-unknown-unknown/release/telorite_plain_wasm_control.wasm --auth
```

The standalone plain-Wasm control runs Storage V2 KV/CAS/transactions and
checks that lease acquisition returns `Unsupported` for both the backend and
its transactions. A separate build with auth repeats those checks and exercises
scope processing and a storage-backed OAuth lookup. The loader traps on any host call.
This does not test random-token generation, full OAuth, the native drivers,
or support for the whole Teloxide workspace. The Emscripten workerd probe uses
the actual std clock and checks lease expiry, renewal, fencing and release
on both the in-memory backend and its transactions.

## Exact dependency set

- [Official example and worker-build](https://github.com/cloudflare/workers-rs/tree/204bdca762779083edd204c647e8fcc91b5f5211/examples/emscripten-tokio): workers-rs `204bdca762779083edd204c647e8fcc91b5f5211` (worker/worker-build 0.9.0).
- [Cloudflare Tokio tag](https://github.com/guybedford/tokio/tree/1.54.1-cf.emscripten): Tokio/Tokio macros `139555e3a8802bd35203a839bfc00898dc9a6118`. [Upstream #8484](https://github.com/tokio-rs/tokio/pull/8484) is closed without merge; this is a downstream runtime.
- [Mio](https://github.com/tokio-rs/mio/commit/5e2b24a46287dfe06ad025b6ff5b997497bdb606) `5e2b24a46287dfe06ad025b6ff5b997497bdb606`; ABI-matched [wasm-bindgen](https://github.com/wasm-bindgen/wasm-bindgen/commit/c53e7bdca8b9884f0eb4ac06f3dd92bec4266e02) source and CLI `c53e7bdca8b9884f0eb4ac06f3dd92bec4266e02` (0.2.130).
- Reqwest 0.13.5 from crates.io (archive SHA-256
  `16a1cfa75cc186dd73d5818e510e042e40927bccc9c236b061cea97e1eb08029`).
  The isolated downstream patch selects its existing Fetch/FormData client
  for Emscripten and imports `globalThis.fetch`. The latter avoids an
  observed build without a Worker entrypoint: a bare global fetch import
  displaced the wasm-bindgen JS export to `fetch2`.
- Official worker-build installs Emscripten 7.0.0, applies its epoll and
  asynchronous DNS patches, and adds `tokio_unstable` and
  `wasm_bindgen_unstable_tokio`. Rust beta snapshot is 2026-12-05
  (compiler commit `a9eafdc7106a5e2d17095497c92f01f0de02a1d9`). Miniflare
  `5.20261110.1-beta` uses workerd `1.20261110.1`; npm lock is checked in.

## What the probes cover

| Lane | Assertion and limit |
|---|---|
| Native baseline / opt-in multi-thread | Same runtime probe with upstream Tokio: spawn, local `Rc` future, bounded channels, timer, abort and timeout. |
| Plain WASM | Execute Storage V2 and auth/storage logic in Node; not Workers/Tokio networking. |
| Emscripten + local workerd | Hosted Tokio event loop, cancellable tasks, local futures, timers and channels. |
| Actual Teloxide | The fixture calls real `Bot::get_me`, exercises a bounded webhook batch through the existing Dispatcher, edits with rendered HTML, and sends memory document/photo multipart. The recorder verifies serialized request bodies, matching attachment references and bytes, and exact API method count. |
| SQLite | One fixture persists a dispatch receipt. The separate `DurableObjectSqliteStorage` fixture exercises Storage V2 byte operations, versioned CAS and leases in a SQLite Durable Object: namespaces, binary/empty values, stale and foreign tokens, competing same-token writes, lease exclusion/renew/release/expiry with strictly increasing fencing across restart, and persistence after restart. Transactions are not implemented on this backend (`transactions: false`). No D1, SQLx or public RPC. |
| Concurrent network I/O | Controlled Fetch response barrier plus three actual parallel Tokio TCP connections to a loopback HTTP server. |
| Live network | Optional external TCP and HTTPS checks. No deployed Worker, real bot token or live Telegram calls are part of the test. |

### Component runtime probes (`/probe/components/*`, `probe-components.cjs`)

`src/components_probe.rs` moves the optional components from compile-only to
runtime evidence in local workerd. Each route returns JSON evidence and the
script asserts it; existing probes are untouched.

| Route | What it proves (and limit) |
|---|---|
| `GET /probe/components/drafter` | Real `Drafter::snapshots` worker in a `LocalSet`: scripted fake backend journal `update:alpha → update:beta → finish:final`, flush revisions `[1, 2]`, counting NoopLimiter (3 acquires). Telegram wire backends need a live Bot API and are **not** exercised. |
| `GET /probe/components/outbound` | Direct `OutboundQueue::new` pollable actor via `spawn_local` (not `new_spawn`): grant observed, second grant waits out a capacity-1/300 ms window (`second_wait_ms` ≈ 300), `handle.shutdown()` exits the actor. |
| `GET /probe/components/throttle` | `ThrottleCompat::new` over `Bot` at the synthetic fixture origin: limits round-trip through the actor, throttled `SendMessage` succeeds (`message_id` 73), actor exits on wrapper drop. Also indirect outbound evidence. Only the fixture `SendMessage` shape is used, in the new script's own fixture. |
| `GET /probe/components/statistics` | `StatsStore` (`storage` feature) over in-memory V2: ingest + duplicate replay, author projections, `cumulative_returns` snapshot (horizons 1/7/30), reaction window counts. In-memory backend only, not the DO SQLite backend. |
| `GET /probe/components/moderation` | `execute_restriction_batch` with a hand-written stub `ModerationStore` (the crate ships no in-memory store product) and a recording `TelegramEffectPort`: exact call sequence `prepare_batch → start_prepared → telegram_mute → mark_succeeded`, outcome `applied:42`, plus a pure `decide_undo_claim` decision. No real Telegram effect. |
| `GET /probe/components/oauth-do` | Full public OAuth flow **inside a SQLite Durable Object**: `OAuthServer<DurableObjectSqliteStorage>` register → authorize (PKCE S256) → `exchange_code` → `validate_access` with caller-supplied timestamps; validated subject/scope returned, token material never returned. |
| `GET /probe/components/axum-rmcp` | Axum adapter `router` dispatched via tower `oneshot`: unknown route 404, discovery 200 with issuer, `/authorize` without identity extension 401. RMCP: real `StreamableHttpService` behind `BearerAuthLayer` — tokenless JSON-RPC `initialize` rejected 401, with a minted bearer token the initialize handshake returns 200 (`protocolVersion 2025-03-26`, serverInfo `rmcp 3.15.0`). The rmcp service requires `Host: localhost` (its default host allowlist) and an `MCP-Protocol-Version` header; both are set by the probe. |

The JSON reports raw/gzip WASM, wall time from initiating local workerd to the
first response, p50/p95/p99 of 50 dptree fixture HTTP round trips, and (where
available) Linux workerd process RSS and peak RSS. The cold measurement includes
the local harness, module loading and first request; memory is whole-process,
not isolate memory. Neither figure is a production Cloudflare benchmark.

## Experimental boundaries

- The Worker depends on the checked-out workspace crates directly. Select
  `workers` with native defaults disabled. Emscripten uses host Fetch and
  does not request Tokio's multi-thread runtime. The external runtime and
  Fetch patches are still required; an unpatched Emscripten build is not
  supported by this experiment.
- On Emscripten poll Bot sends inside a Tokio `LocalSet` (see
  `src/bot_probe.rs`). The bridge creates and polls JS Fetch values only in
  an owned local task, returns Rust data to the existing `Send` request
  future, and aborts the local task on drop. This does not claim parity with
  a long-lived Dispatcher across Worker requests. The Dispatcher fixture
  owns one `LocalSet` per request; keyed order is per Dispatcher instance,
  default and error handlers are exercised. Dropping the dispatch scope aborts
  both owned worker handles, even if hosted Tokio schedules them outside the
  `LocalSet`. The fixture waits for actual handler drops on cancellation. This does not claim global ordering,
  a production long-poll or webhook server, client-disconnect propagation, or
  native panic-unwind parity.
- Workers Fetch owns the HTTPS connection. The adapter retains the native
  default 17 s request timeout, preserves the timeout signal and drops
  arbitrary host exception text rather than exposing sensitive URL data.
  Host proxies, native TLS selection and native TCP client options are not
  control knobs for this Fetch path.
- Reqwest's existing FormData implementation supports memory attachments,
  file IDs and URLs. Filesystem-path and reader uploads are rejected before
  HTTP with `Unsupported` in this experimental Fetch adapter; they are not
  silently dropped or buffered. Native upload streaming is unchanged.
- The streaming dependency in the Emscripten Reqwest overlay is aligned
  with the Worker SDK's `wasm-streams 0.7.1`; 0.5.0 failed unwind safety
  checks against the pinned wasm-bindgen.
- [YouKnow's WASM fork](https://github.com/YouKnow-sys/teloxide/commit/e0ed6e43f6550e4a72bc144fa0e2a0d56cddbc9f)
  informed the target boundaries. This experiment does not copy its
  Dispatcher or make the native Teloxide API Cloudflare-specific.

## Previous isolated build evidence (#759)

With the pinned stack, the Bot wire fixture and SQLite restart probe both
passed in the same Worker bundle. The fixture used a single-update Telegram
wire body as well as a two-update batch, rejected an oversized body and
checked a controlled Fetch deadline. The receipt persisted before the
HTTP success response. The separate native compile control confirmed that
Bot request and download-stream futures still satisfy `Send` on native.

One local run of this bundle: **3,493,405 bytes raw / 1,064,461 gzip**,
**189 ms** launch-to-first-response, **1.54 / 2.76 ms p50/p95** for 50
fixture round trips, **136,892 KiB** peak whole-process workerd RSS.
The measurements are local checks only.
