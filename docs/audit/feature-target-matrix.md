# Feature/target compatibility matrix

Source: `[features]` sections of `crates/*/Cargo.toml` at commit `00e24f93`
(read by coordinator 2026-12-14; full cfg/target cross-check in B9).

| Crate | Feature | Meaning | Requires/target |
|---|---|---|---|
| teloxide-core | `native-tls` (default) | reqwest native-tls | native |
| teloxide-core | `rustls`, `rustls-native-roots` | reqwest rustls (alias: platform verifier) | native |
| teloxide-core | `nightly` | `type_alias_impl_trait`, doc_cfg | nightly rustc |
| teloxide-core | `throttle`, `trace_adaptor`, `erased`, `cache_me`, `full` | bot adaptors | any |
| teloxide-core | `workers` | Emscripten host-Fetch path (tokio/rt) | wasm32/emscripten, experimental |
| teloxide | `default` | native-tls + ctrlc_handler + core/default | native |
| teloxide | `workers` | forwards core workers | experimental |
| teloxide | `webhooks`, `webhooks-axum` | webhook listeners (+axum/tower) | native |
| teloxide | `drafter`, `rich-text`/`time-rendering`, `typed-reply-filter`, `star-transaction-stream`, `update-queue-limit` | framework layers | native |
| teloxide | `sqlite-storage-*`, `postgres-storage-*`, `redis-storage`, `turso-storage`, `cloudflare-sqlite-storage`, legacy `sqlx` alias | storage driver forwards (weak feature deps) | per-driver |
| teloxide-storage | `cloudflare-sqlite-storage` | worker crate dep | Emscripten/Workers only |
| teloxide-storage | `sqlx` + per-driver `sqlite/postgres/redis/turso-storage-{nativetls,rustls}` | backends (in-mem always compiled) | native |
| teloxide-auth | `storage`, `oidc` (rsa), `axum-adapter`, `rmcp-adapter` | OAuth core over Storage V2; RS256; HTTP/MCP adapters | native |
| teloxide-auth | `wasm-js` | getrandom Web Crypto | wasm32-unknown only |
| teloxide-statistics | `render` (default), `sentiment`, `engagement`, `reputation` (anyhow), `storage` (V2) | computation modules | native |
| teloxide-macros, teloxide-moderation, teloxide-renderer | (no custom features) | — | native |

Rules (root + crate AGENTS.md): a compile-time feature must not silently
enable a new runtime policy; `full` excludes nightly/TLS features; storage
weak forwards must not implicitly activate the legacy `sqlx` alias.
