# Workspace architecture and dependency map

Baseline: `00e24f9368979b7c1a6fbe8ef62916ee4bb45b58`. Facts below are from
crate `lib.rs` files and `Cargo.toml` manifests at this commit; per-subsystem
detail is filled from batch reports B1–B9 (see [registry.md](registry.md)).

## Crate map

| Crate | Role | Key public surface |
|---|---|---|
| `teloxide-core` | Telegram Bot API 10.5 bindings: types, payloads, requests, transport, outbound scheduling, multipart | `Bot`, `Requester` trait family, `types::*`, `payloads::*`, adaptors (throttle/trace/cache_me/erased) |
| `teloxide` | Application framework above core: dispatching (dptree), dialogue+storage, polling/webhooks, REPL, sugar/utils, drafter | `Dispatcher`, `dispatching::*`, `update_listeners::*`, reexports all of `teloxide-core::*` |
| `teloxide-storage` | Dialogue storage backends + Storage V2 (CAS/lease) contracts | `StorageV2` repositories; backends: in-memory, SQLite, Postgres, Redis, Turso, Cloudflare SQLite |
| `teloxide-auth` | OAuth authorization-server core, OIDC RS256 verifier, Telegram identity, axum/RMCP adapters | auth errors, identity types; features `storage`, `oidc`, `axum-adapter`, `rmcp-adapter`, `wasm-js` |
| `teloxide-macros` | Proc-macros (`BotCommands` derive family, `unzip`) | derive-generated command parsing |
| `teloxide-renderer` | Rich-text rendering: HTML escaping, MarkdownV2, render IR | HTML/Markdown renderers |
| `teloxide-statistics` | Engagement/reputation/sentiment computation + opt-in V2 persistence | pure computation API by default (`render` feature) |
| `teloxide-moderation` | Single-`lib.rs` moderation crate (2,199 lines) | see B8 |

```mermaid
flowchart TB
    subgraph apps[Downstream applications]
        A[Bot applications]
    end
    A --> T[teloxide]
    T --> C[teloxide-core]
    T --> M[teloxide-macros]
    T --> S[teloxide-storage]
    T --> R[teloxide-renderer]
    AU[teloxide-auth] --> S
    AU --> AX[axum / rmcp adapters]
    ST[teloxide-statistics] -.->|optional V2| S
    C --> TK[tokio / reqwest]
    TG[Telegram Bot API 10.5] <-->|HTTPS JSON / multipart| C
    LE[update_listeners: polling/webhooks] -->|Update stream| T
```

## Layering rules (verified in source)

- `teloxide-core` is `#![forbid(unsafe_code)]` (`crates/teloxide-core/src/lib.rs:79`)
  and must stay usable without `teloxide`, its dispatcher or proc-macros
  (`crates/teloxide-core/AGENTS.md`). `teloxide` likewise forbids unsafe
  (`crates/teloxide/src/lib.rs:129`) and reexports `teloxide_core::*`
  (`crates/teloxide/src/lib.rs:157`).
- Code generation input is canonical JSON IR
  `crates/teloxide-core/src/codegen/bot_api_ir.json`, reproduced by the DOM
  lane in `tools/bot-api-dom/`; `schema.ron` no longer exists (core AGENTS.md).
  Generated code is feature-gated behind `#[cfg(test)] mod codegen` in core
  lib.rs:137; generation/normalization details: B4.
- One canonical owner per invariant (root AGENTS.md): shared Bot API semantics
  live in core; framework conveniences consume, never shadow, them.

## Runtime data flow (high level)

```mermaid
sequenceDiagram
    participant TG as Telegram
    participant L as update_listeners (polling/webhooks)
    participant D as Dispatcher + dptree filters
    participant H as Handler
    participant B as Bot / outbound scheduler
    participant S as dialogue StorageV2
    TG->>L: Update (getUpdates / webhook POST)
    L->>D: stream of Update
    D->>D: filter chain, dependency injection
    D->>H: invoke handler (bot, deps...)
    H->>S: load/save dialogue state (CAS)
    H->>B: send_* request (payload -> JSON/multipart)
    B->>TG: HTTPS via reqwest transport
```

## Targets and runtimes

Native (tokio) is the primary target. Experimental paths, all feature-gated:
`workers` (Emscripten host-Fetch; core/teloxide features `workers`),
`cloudflare-sqlite-storage` (Cloudflare Workers Durable Objects SQLite),
`wasm-js` in teloxide-auth (Web Crypto entropy for bare `wasm32-unknown`).
Details and gaps: [feature-target-matrix.md](feature-target-matrix.md), B9.
