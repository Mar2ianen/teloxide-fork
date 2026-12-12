# Experimental Cloudflare Tokio WASM control

This is a non-production, single-threaded Worker probe, not a WASM port of
`teloxide::Bot` or `Dispatcher`. The workspace, the patch table and the lock
are isolated from Teloxide's normal build. No target is set for the root
workspace. Native control uses registry Tokio with an explicit optional
`multi-thread` feature, not the Cloudflare fork. No Rayon dependency.

## Reproduce

From this directory on Linux with Git, Rustup, Node 24.24.0, a native C
toolchain and network access to public dependencies:

```sh
bash setup-workers.sh
bash build-workers.sh
npm ci --ignore-scripts --no-audit --no-fund
node probe-workerd.cjs
# Separate, optional external network checks against example.com:
node probe-workerd.cjs build/index.js --live-network
```

The default run executes the WASM in real local workerd (Miniflare); its
outbound Fetch barrier and Reqwest JSON/multipart recorder are in-process
fixtures, not real external HTTP/TLS or Telegram. `--live-network` replaces that barrier with a real, fixed public
HTTPS destination and also runs the raw Tokio TCP probe. It does not need
or send a bot token. The live checks exercise host TLS, not Rustls or
Reqwest TLS. No Cloudflare deployment is necessary.

Native and plain WASM controls:

```sh
rustup toolchain install beta-2026-12-05 --profile minimal --target wasm32-unknown-unknown
cargo +beta-2026-12-05 run --locked --manifest-path native/Cargo.toml
cargo +beta-2026-12-05 run --locked --manifest-path native/Cargo.toml --features multi-thread
cargo +beta-2026-12-05 build --locked --manifest-path plain/Cargo.toml --target wasm32-unknown-unknown --release
node plain/probe.cjs plain/target/wasm32-unknown-unknown/release/telorite_plain_wasm_control.wasm
```

The plain binary executes a real `teloxide-auth` normalization and scope
check. The loader traps on any host call; this does not test random-token
generation, real OAuth, or support for the whole Teloxide workspace.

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
| Native baseline / opt-in multi-thread | Same Rust runtime probe with upstream Tokio: task spawning, local `Rc` future, bounded channels, timer, abort and timeout. |
| Plain WASM | Execute portable Teloxide auth scope logic in Node; not Workers/Tokio networking. |
| Emscripten + local workerd | Worker endpoint exercises spawned and local futures, bounded channels, timers, abort and timeout under the hosted event loop. |
| dptree | Routes one typed fixture and rejects another through real dptree; not a Telegram webhook or full Dispatcher. |
| Concurrent I/O | Two outbound Fetch calls must reach a controlled service before either receives a reply. This deliberately is not a real Telegram call. |
| Reqwest WASM backend | Verify JSON encoding and actual FormData field names, filename, MIME, caption and non-UTF-8 bytes against a controlled Fetch service. No Telegram API semantics. |
| TCP loopback | Three actual concurrent `tokio::net::TcpStream` HTTP requests in workerd, checked by a barrier in a real local Node server. This is not external egress. |
| Live network | Optional two public HTTPS Fetch calls plus ordinary Tokio TCP/HTTP. No native Reqwest TLS claim. |
| Bot API | **Not implemented in this slice.** No live `getMe`, webhook, text/Rich, uploads, edits, or callbacks. |
| Renderer / macros | **Not verified as a combined Teloxide Worker.** The renderer currently depends on `teloxide-core`; proc macros are host-side. |

The JSON reports raw/gzip WASM, wall time from initiating local workerd to the
first response, p50/p95 of 50 dptree fixture HTTP round trips, and (where
available) Linux workerd process RSS and peak RSS. The cold measurement includes
the local harness, module loading and first request; memory is whole-process,
not isolate memory. Neither figure is a production Cloudflare benchmark.

## Local evidence on next `04e326a6`

A release build ran on local workerd: runtime and dptree route assertions
passed; the Fetch and multipart recorder checked the three request bodies;
three TCP requests reached the loopback server concurrently. Native stock
Tokio passed with and without `multi-thread`; the 54,181-byte plain WASM
auth control executed in Node without calling a host stub.

One local run of the Worker: **805,381 bytes raw / 311,459 bytes gzip**,
**242 ms** launch-to-first-response, **1.86 / 3.56 ms p50/p95** for 50
fixture round trips, **104,132 KiB** peak whole-process workerd RSS.
WASM memory declaration: 275 pages (17.19 MiB) initially, not shared.
The optional external TCP and HTTPS checks were attempted separately;
both stopped at DNS in this environment. No deployed Worker or live
Telegram call was verified.

## Why the real Teloxide path is separate

On the original next tree, the facade and storage enable Tokio
`rt-multi-thread` in normal dependency declarations. Merely lifting those
in an isolated copy let the minimum facade reach a second blocker:
Reqwest 0.13.5 chooses its native client on Emscripten, while Hyper-util
0.1.22 hides `HttpConnector` and `HttpInfo` for `target_family = "wasm"`.
This is not fixed by omitting the Rustls feature. The empty
`wasm32-unknown-unknown` target also has no Tokio TCP support.

The Fetch/FormData experiment selects that existing Reqwest implementation
without touching the root workspace. It does not yet adapt Teloxide's
requirement for Send futures or thread-backed tasks; retain its per-request
timeout in the port. Workers host TLS is not a native Rustls connector.
For local dispatch, [YouKnow's WASM fork](https://github.com/YouKnow-sys/teloxide/commit/e0ed6e43f6550e4a72bc144fa0e2a0d56cddbc9f)
is useful reference: local futures and memory multipart, not a patch to
apply blindly. Pass an already resolved `Me` into one-update dispatch;
do not do a fresh `getMe().expect()` per update or claim equivalent worker
queue/backpressure. Verify real request paths/payload bytes before trying a
dedicated live Telegram test bot. Do not blanket-disable Emscripten VFS or
alter the native API/contracts to get a green WASM build.
