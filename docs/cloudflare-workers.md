# Cloudflare Workers support (0.21.1 line)

Status: experimental, opt-in. Native remains the primary supported
target (see `STABILITY.md`). This document describes the Workers
surface that is proven on this branch, per target, using these
evidence levels:

- **COMPILES** — `cargo check` passes for the target.
- **LINKS** — a runnable bundle/rlib links.
- **RUNTIME PASS** — executed successfully in the stated runtime.
- **UNSUPPORTED** — explicitly rejected or unavailable; the library
  reports a diagnostic (`Unsupported` errors, `capabilities()` flags)
  instead of silently falling back.

## Targets and toolchains

| Target | Toolchain | Status |
|---|---|---|
| `wasm32-unknown-emscripten` + Cloudflare-patched Tokio | beta-2026-12-05 (commit `a9eafdc71`), Emscripten 7.0.0 via worker-build, Tokio `1.54.1-cf.emscripten@139555e3`, patched Reqwest 0.13.5 Fetch adapter | **RUNTIME PASS** in local workerd (Miniflare): Bot/Dispatcher fixtures, SQLite DO probes, concurrent Fetch/TCP barriers |
| `wasm32-unknown-unknown` | repo-pinned nightly-2026-04-01 | **COMPILES** for the minimal and extended profiles below; plain Node probe PASS for storage/auth logic only. HTTP runtime is **UNVERIFIED** (no stock HTTP backend in this environment; use the Emscripten lane for Workers) |
| native (host) | nightly-2026-04-01 / stable | **RUNTIME PASS** — full native test suites; Workers cfg gates do not change native defaults |

Stock crates.io Tokio cannot compile the Emscripten+workers lane
(`Features net,process,signal are not supported on
wasm32-unknown-emscripten`, mio cascade). The patches live only in
`experiments/cloudflare-tokio/Cargo.toml` and are never copied into
the workspace manifests; native resolution is unaffected.

Note: the wasm cfg gates are keyed on `target_arch = "wasm32"`, so
`wasm32-wasi` falls under the same gates; `wasm32-wasi` itself is
unsupported and untested.

## Profiles

Minimal Workers profile (verified COMPILES on wasm32-unknown-unknown,
RUNTIME PASS on Emscripten via the experiment):

```toml
teloxide = { version = "0.21", default-features = false, features = ["workers"] }
teloxide-core = { version = "0.17", default-features = false, features = ["workers"] }
```

Extended profile (also verified COMPILES on wasm32-unknown-unknown):

```toml
teloxide = { version = "0.21", default-features = false, features = [
  "workers", "drafter", "macros", "throttle", "typed-reply-filter",
  "update-queue-limit", "rich-text-projection",
] }
teloxide-core = { version = "0.17", default-features = false, features = ["full"] }  # throttle, erased, cache-me, trace_adaptor
teloxide-statistics = { version = "0.2", features = ["storage"] }
teloxide-auth = { version = "0.1", features = ["storage", "oidc", "wasm-js", "axum-adapter"] }
```

Defaults that break wasm and must stay off: `native-tls` (host Fetch
does TLS), `ctrlc_handler` (no signals), Tokio `rt-multi-thread`
(single-threaded isolate runtime), `webhooks-axum` as a listener
(no listening sockets; serve the Router yourself, see below),
sqlx/redis/turso storage features.

## Runtime model

- **One `LocalSet` per Worker request.** Bot requests on
  Emscripten+workers run inside a `spawn_local` bridge task; only
  owned data crosses back, so outer request futures stay `Send`
  (dptree endpoints require that). Direct `Bot` calls outside a
  Worker request scope are not a supported shape.
- **Finite listeners only.** Long polling (an infinite stream) has no
  host to live in across invocations. The webhook shape is: accept
  one update, dispatch it with a finite listener, drain, respond.
  See `workers-starter/` for the pattern.
- **Dispatcher workers** run as local tasks inside that scope
  (`spawn_local`); dropping the scope aborts them. Handler futures
  bound for `tokio::spawn` workers are still `Send`-bounded on
  native; on wasm the Drafter worker is `spawn_local` (Drafter must
  be created inside a `LocalSet`).
- **Timeouts:** the native 17s request timeout is applied per
  request on the Fetch path; the 5xx 10s delay inside transport
  consumes most of that budget — keep it in mind for long-poll
  timeouts (do not use server-side long polling on Workers).
- **No `unsafe impl Send` for JS values.** Send bounds are dropped
  only where the runtime is provably single-threaded, via the
  `RequestFuture`/`DownloadSend`/`DrafterFutureSend`/
  `ListenerStreamSend` boundary traits.

## Transport

- HTTPS/TLS is the host's (Fetch). Proxies, `tcp_nodelay`, connect
  timeouts and native TLS selection are not honored on the Fetch
  path; `TELOXIDE_PROXY` is ignored there by design.
- No TCP/DNS APIs: anything needing sockets (sqlx drivers, Redis
  pools, raw Tokio TCP outside the patched runtime's loopback
  support) is unsupported.
- Uploads: memory bytes, file IDs and URLs work through Reqwest's
  FormData Fetch implementation. Filesystem-path and reader uploads
  fail before HTTP with `Unsupported` (no silent buffering, no
  silent drops). Native streaming uploads are unchanged.
- Downloads: streaming responses pass through; the loopback
  local-file copy path is native-only.

## Storage

| Backend | CAS | Leases/fencing | Transactions | Workers status |
|---|---|---|---|---|
| `DurableObjectSqliteStorage` (SQLite DO) | yes, single-statement | yes (persisted fencing counter, single-statement conditional upsert/renew/release) | **no** (`transactions: false`; trait not implemented) | RUNTIME PASS in workerd probes (CAS, leases incl. expiry/fencing across restart); Emscripten-only (`cloudflare-sqlite-storage` feature) |

Transactions are not implemented on the DO backend: workerd's `SqlStorage.exec` rejects `BEGIN IMMEDIATE`, and the `transactionSync` API is not reachable from `open(SqlStorage)` with the current worker crate bindings. No buffered emulation is offered either — a failed commit-replay could leave an applied prefix behind (violating retry-the-whole-transaction) and a transactional lease would issue a predicted fencing token before commit. Use the autocommit conditional operations (CAS/leases); true atomicity is a follow-up requiring a `Storage`-handle-based open, raw `transactionSync` bridging, and durable monotonic fencing across commit/rollback.
| `InMemKvStorage` | yes | returns `Unsupported` on bare wasm | yes (snapshot) | COMPILES; native unit tests exist, wasm runtime UNVERIFIED — volatile, leases unsupported without a monotonic clock source |
| `TursoKvStorage` | yes | yes | yes | COMPILES (wasm compile-checked in CI matrix, compile only); runtime requires a local file — **unsupported in Workers** |
| SQLite/Postgres (sqlx) | yes | yes | yes | **UNSUPPORTED** (compile fails: mio/openssl; no TCP drivers in Workers) |
| `RedisKvStorage` | yes | yes (Lua) | no | **UNSUPPORTED** (compile fails: mio; TCP pool) |
| D1 | — | — | — | **ABSENT** (no implementation) |

Dialogue storage (`dialogue` feature) compiles on
wasm32-unknown-unknown; there is no Durable Object dialogue adapter
yet — dialogue state on Workers should go through your own DO-backed
`Storage` implementation or a follow-up adapter.

## Auth

- Telegram Login Widget / Mini App verification: pure HMAC/SHA-256,
  COMPILES; native unit tests exist, wasm (Workers) runtime UNVERIFIED
  (plain-wasm probe covers scope/storage paths).
- OAuth2/PKCE core (`OAuthServer` over `KvStorage+VersionedStorage`):
  RUNTIME PASS in workerd (full register -> authorize (PKCE S256) ->
  exchange -> validate flow over `DurableObjectSqliteStorage` inside a
  DO fetch handler; caller-supplied time, no token material returned).
  COMPILES with `wasm-js` (WebCrypto entropy). Multi-record flows are
  best-effort, not transactional.
- OIDC: RS256 verification against consumer-supplied JWKS; no
  discovery fetch in-crate.
- Axum adapter: returns a `Router` and never serves; its axum
  dependency carries no `http1`/`tokio` server features. RUNTIME PASS
  in workerd via `tower::ServiceExt::oneshot` (discovery 200, unknown
  route 404, missing identity extension 401).
- RMCP adapter: RUNTIME PASS in workerd via tower oneshot against a
  real `StreamableHttpService` behind the bearer gate (tokenless
  initialize -> 401, minted bearer -> 200, protocol 2025-03-26).
  This is a handshake-level probe, not MCP conformance certification.

## Application crates

Runtime evidence below is from the experiment's components probe
(`experiments/cloudflare-tokio/probe-components.cjs`, local workerd):

- `teloxide-renderer`: COMPILES (inherits core); rich-text projection
  included in the extended profile and compile-checked in the CI
  wasm32-unknown-unknown matrix (as are the extended `teloxide`
  features above and `turso-storage`, compile only).
- `teloxide-statistics`: RUNTIME PASS (`StatsStore` over in-memory V2:
  ingest, duplicate replay, author projections, cumulative returns;
  DO-SQLite backend for statistics is not separately probed).
- `teloxide-moderation`: RUNTIME PASS for the executor flow against a
  hand-written stub store port and a recording Telegram port (no real
  Telegram effect; supply DO-backed ports in production). COMPILES on
  wasm32-unknown-unknown.
- Drafter (`teloxide` feature): RUNTIME PASS in workerd with a
  scripted backend inside `LocalSet` (worker runs via `spawn_local`);
  Telegram wire backends are not exercised by the probe (they need a
  Bot API fixture per backend family).
- Outbound/Throttle: RUNTIME PASS (pollable `OutboundQueue` actor via
  `spawn_local`: grant, capacity wait, shutdown; `ThrottleCompat`
  actor plus a throttled fixture `sendMessage`).
- `teloxide-macros`: host-side proc-macro; generated code uses no
  native-only APIs. Downstream wasm viability depends on the runtime
  crate compiling for the target.

## dptree dependency

Neither the experiment nor the starter depends on `dptree` directly:
both use the `teloxide::dptree` re-export, so handler types always
share the single crate identity Teloxide itself pins (no direct
registry pin that could drift into a second, incompatible identity).
At this head Teloxide still pins registry `dptree = "0.5.1"`. PR #815
*pins Teloxide to the stable dptree 0.6.0 fork* and is still open; the
fork was verified to compile for both wasm32-unknown-unknown and
wasm32-unknown-emscripten in a scratch crate. After #815 lands on the
integration line, only the experiment/starter lockfiles need updating
(same `teloxide::dptree` paths, new resolved identity), followed by a
locked rebuild and a full probe rerun; any dptree 0.6 API surface
change would surface there, at the Teloxide pin, not in these
manifests.

## Measurements (local workerd, this tree)

- Experiment bundle (all probes linked): 7,231,924 B raw / 2,222,002 B
  gzip; launch-to-first-response ~248 ms; dispatch fixture round trips
  (50 samples) p50 1.53 ms / p95 3.88 ms / p99 5.23 ms.
- Starter bundle: 3,420,423 B raw / 1,022,995 B gzip (file size; `gzip -c`)
  (`wrangler deploy --dry-run`: 3506.93 KiB total upload / 1035.44 KiB
  gzip), vs the earlier #759 experiment baseline of 3,493,405 B raw /
  1,064,461 B gzip for the fixture-only bundle.
- Numbers are local Miniflare/workerd fixtures on one machine, not
  production Cloudflare measurements; whole-process RSS quoted by the
  probes is not isolate memory. CPU time is not separately metered by
  the probes (handler wall times only).

## Starter

`workers-starter/` is a minimal production-shaped Worker serving only
`POST /webhook`: required webhook secret check (fail-closed — an
unset/empty `WEBHOOK_SECRET` rejects every delivery with 503 before
the body is read or a receipt is claimed; a wrong secret is 401),
Durable Object receipt idempotency (for single-update deliveries, at
most once per `update_id`, survives restarts; batch bodies with more
than one update are rejected with 400, and a missing
`TELEGRAM_BOT_TOKEN` is a 503 checked before the receipt is claimed),
finite Dispatcher listener per request, Bot reply via host Fetch.
A dispatch failure after the receipt is claimed returns 502, and
retries then read as duplicates.

The receipt response is typed (`ReceiptResponse { duplicate: bool }`
with `deny_unknown_fields`): a shape violation (missing field, wrong
type, unknown field, non-JSON) returns 502 explicitly before any
dispatch. Residual at-most-once semantics are unchanged: the Durable
Object inserts the receipt before responding, so a malformed DO
response after the claim still consumes the update — the 502 is the
signal of that loss and retries read as duplicates. This acceptance
protocol relies on the starter's own DO code returning exactly
`{"duplicate": bool}`. The starter probe covers both loss shapes:
concurrent identical deliveries dispatch exactly once, and a failing
`sendMessage` after the claim yields 502 with one attempt, after
which redelivery reads as `duplicate: true` with no second send.

Receipts are never pruned by the starter: every accepted `update_id`
stays as a row in the single global `ReceiptStore` Durable Object (one
hot object for all traffic). Production deployments need a
pruning/retention policy (e.g. DO alarms deleting receipts older than
Telegram's retry window) before this grows unbounded.

From the repository root:

```sh
cd experiments/cloudflare-tokio && bash setup-workers.sh   # pinned tooling, once
cd ../..
bash workers-starter/build-starter.sh                     # -> workers-starter/build/index.js
mkdir -p workers-starter/target/tmp
MINIFLARE_ROOT=$PWD/experiments/cloudflare-tokio \
  TMPDIR=$PWD/workers-starter/target/tmp \
  node workers-starter/probe-starter.cjs workers-starter/build/index.js
cd workers-starter        # wrangler reads wrangler.toml from here, not the repo root
npx wrangler deploy --dry-run   # optional: bundle check without deploying (no login needed)
npx wrangler secret put TELEGRAM_BOT_TOKEN
npx wrangler secret put WEBHOOK_SECRET
npx wrangler deploy
cd ..
```

(`wrangler secret put` / `wrangler deploy` need `npx wrangler login`
or `CLOUDFLARE_API_TOKEN`; `--dry-run` does not. The dry-run was run
for this revision: Total Upload 3507.18 KiB / gzip 1035.85 KiB
(wrangler 4.173.1). Starter WASM alone: 3,420,676 bytes raw /
1,023,589 gzip — compare the #759 experiment baseline of 3,493,405 /
1,064,461 in `experiments/cloudflare-tokio/README.md`.)

Register the webhook with the same secret and verify delivery:

```sh
curl "https://api.telegram.org/bot<TOKEN>/setWebhook" \
  -d "url=https://<your-worker>.workers.dev/webhook" \
  -d "secret_token=<WEBHOOK_SECRET>"
curl "https://api.telegram.org/bot<TOKEN>/getWebhookInfo"
```

## Migrating a native bot

1. Replace `Bot::from_env()`/polling main loop with a fetch handler;
   read `TELEGRAM_BOT_TOKEN` from Worker secrets, never hardcode.
2. Drop `default-features` (native-tls, ctrlc, webhooks) and select
   the minimal profile above; keep native defaults for native builds
   behind target-specific manifest sections if you ship both.
3. Replace the polling listener with finite per-request dispatch;
   long-poll timeouts do not apply (transport budget is 17s and the
   invocation is request-scoped).
4. Replace file path uploads with memory/file-id/URL uploads, or
   upload via R2/KV first and reference by file id.
5. Move dialogue/session state to a Durable Object SQLite backend
   (`DurableObjectSqliteStorage`) or your own DO adapter; DO leases
   are supported, DO transactions are not implemented
   (`transactions: false`; see the storage table note).
6. Expect at-least-once Telegram delivery: deduplicate by
   `update_id` in the DO before dispatch (starter pattern, scoped to
   single-update deliveries — the starter rejects batch bodies with
   400 and checks config such as `TELEGRAM_BOT_TOKEN` before claiming
   any receipt), return 200 quickly after durable acceptance, and
   treat dispatch failure after acceptance as a job to reconcile (the
   starter keeps the receipt and returns 502; retries then read as
   duplicates — choose ack-first vs dispatch-first semantics
   consciously).
7. Ordering: the receipt DO serializes acceptance; per-chat handler
   ordering is only guaranteed within one invocation's Dispatcher.
   Cross-invocation ordering needs a DO queue/session design.
8. Observability: Workers Logs show invocations/CPU/wall time; keep
   secrets and update bodies out of logs.

## Platform limits (official references)

- Workers limits (plans, CPU, memory 128 MB/isolate, subrequests,
  bundle 64 MiB): <https://developers.cloudflare.com/workers/platform/limits/>
- Durable Objects limits and pricing:
  <https://developers.cloudflare.com/durable-objects/platform/limits/> ·
  <https://developers.cloudflare.com/durable-objects/platform/pricing/>
- Workers pricing: <https://developers.cloudflare.com/workers/platform/pricing/>

Free plan highlights from the limits page: 100,000 requests/day,
10 ms CPU per request, 50 subrequests per invocation. Paid removes
the daily-request cap and raises CPU to minutes. Re-check the page
before capacity planning; numbers above are a snapshot.

## Known limitations / follow-ups

- Typed internal-link TDLib oracle lane and full `teloxide-url`
  differential await #634 integration.
- DO storage transactions are not implemented (see storage table
  note); dialogue-on-DO adapter does not exist yet.
- Drafter Telegram wire backends and Statistics-over-DO are not
  exercised by the runtime probes (scripted backends / in-memory
  storage only); RMCP evidence is a handshake probe, not conformance.
- Cross-invocation Dispatcher ordering and long-lived background
  tasks have no Workers analogue; use DO alarms/Queues explicitly.
- Measurements are local-workerd fixtures, not production Cloudflare
  benchmarks; whole-process RSS is not isolate memory.
