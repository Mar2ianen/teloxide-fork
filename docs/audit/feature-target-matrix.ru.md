# Матрица совместимости features/targets

Источник: секции `[features]` в `crates/*/Cargo.toml` на коммите `00e24f93`
(прочитано координатором 14.12.2026; полная сверка cfg/target — в B9).

| Крейт | Feature | Смысл | Требует/target |
|---|---|---|---|
| teloxide-core | `native-tls` (default) | reqwest native-tls | native |
| teloxide-core | `rustls`, `rustls-native-roots` | reqwest rustls (алиас: platform verifier) | native |
| teloxide-core | `nightly` | `type_alias_impl_trait`, doc_cfg | nightly rustc |
| teloxide-core | `throttle`, `trace_adaptor`, `erased`, `cache_me`, `full` | адапторы бота | любой |
| teloxide-core | `workers` | Emscripten host-Fetch (tokio/rt) | wasm32/emscripten, experimental |
| teloxide | `default` | native-tls + ctrlc_handler + core/default | native |
| teloxide | `workers` | проксирует core workers | experimental |
| teloxide | `webhooks`, `webhooks-axum` | webhook-листенеры (+axum/tower) | native |
| teloxide | `drafter`, `rich-text`/`time-rendering`, `typed-reply-filter`, `star-transaction-stream`, `update-queue-limit` | слои фреймворка | native |
| teloxide | `sqlite-storage-*`, `postgres-storage-*`, `redis-storage`, `turso-storage`, `cloudflare-sqlite-storage`, legacy алиас `sqlx` | проксирование драйверов storage (weak deps) | по драйверу |
| teloxide-storage | `cloudflare-sqlite-storage` | зависимость worker | только Emscripten/Workers |
| teloxide-storage | `sqlx` + подрайверные `sqlite/postgres/redis/turso-storage-{nativetls,rustls}` | бэкенды (in-mem компилируется всегда) | native |
| teloxide-auth | `storage`, `oidc` (rsa), `axum-adapter`, `rmcp-adapter` | OAuth-ядро поверх Storage V2; RS256; HTTP/MCP-адаптеры | native |
| teloxide-auth | `wasm-js` | getrandom Web Crypto | только wasm32-unknown |
| teloxide-statistics | `render` (default), `sentiment`, `engagement`, `reputation` (anyhow), `storage` (V2) | вычислительные модули | native |
| teloxide-macros, teloxide-moderation, teloxide-renderer | (нет кастомных features) | — | native |

Правила (корневой и крейтовые AGENTS.md): compile-time feature не должна
молча включать новую runtime-политику; `full` исключает nightly/TLS;
weak-форварды storage не должны неявно активировать legacy-алиас `sqlx`.
