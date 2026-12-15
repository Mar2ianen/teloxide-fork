## Cargo features

| Feature              | Description |
|----------------------|-------------|
| `webhooks`           | Enables general webhook utilities (almost useless on its own). |
| `webhooks-axum`      | Enables webhook implementation based on axum framework. |
| `macros`             | Re-exports macros from [`teloxide-macros`]. |
| `ctrlc_handler`      | Enables the [`DispatcherBuilder::enable_ctrlc_handler`] function (**enabled by default**). |
| `throttle`           | Enables the [`Throttle`](adaptors::Throttle) bot adaptor. |
| `cache-me`           | Enables the [`CacheMe`](adaptors::CacheMe) bot adaptor. |
| `trace-adaptor`      | Enables the [`Trace`](adaptors::Trace) bot adaptor. |
| `erased`             | Enables the [`ErasedRequester`](adaptors::ErasedRequester) bot adaptor. |
| `full`               | Enables all the features except `nightly`. |
| `nightly`            | Enables nightly-only features (see the [`teloxide-core` features]). |
| `native-tls`         | Enables the [`native-tls`] TLS implementation (**enabled by default**). |
| `rustls`             | Enables the [`rustls`] TLS implementation. |
| `rustls-native-roots` | Alias of `rustls`: reqwest 0.13 `rustls` already verifies via the platform verifier (OS native roots). |
| `redis-storage`      | Enables the [Redis] storage support for dialogues. |
| `sqlite-storage-nativetls`     | Enables the [Sqlite] storage support for dialogues (depends on `native-tls`). |
| `sqlite-storage-rustls`     | Enables the [Sqlite] storage support for dialogues (depends on `rustls`, conflicts with `sqlite-storage-nativetls`). |
| `cbor-serializer`    | Enables the [CBOR] serializer for dialogues. |
| `bincode-serializer` | Enables the [Bincode] serializer for dialogues. |
| `workers`            | Experimental Cloudflare Workers host-Fetch transport (Emscripten profile; see `docs/cloudflare-workers.md`). |
| `cloudflare-sqlite-storage` | Enables SQLite-backed Durable Object storage (`DurableObjectSqliteStorage`, Emscripten only). |
| `drafter`            | Enables asynchronous latest-wins preview/final delivery with Telegram Drafter backends. |
| `star-transaction-stream` | Enables `BotMessagesExt::try_iter_star_transactions` for reporting pagination errors. |
| `rich-text`          | Opts into the semantic Rich Text pipeline with HTML, developer Markdown and LLM Markdown frontends, shared time/link/emoji bindings and policies. The canonical API is under `utils::rich_text`. |
| `time-rendering`     | Feature-level compatibility alias for `rich-text`; formatter source compatibility is not promised after the semantic Rich Text API migration. |

[Redis]: https://redis.io/
[Sqlite]: https://www.sqlite.org/
[CBOR]: https://en.wikipedia.org/wiki/CBOR
[Bincode]: https://github.com/servo/bincode
[`teloxide-macros`]: https://github.com/teloxide/teloxide-macros
[`native-tls`]: https://docs.rs/native-tls
[`rustls`]: https://docs.rs/rustls
[`teloxide-core` features]: https://docs.rs/teloxide-core/latest/teloxide_core/#cargo-features

[`DispatcherBuilder::enable_ctrlc_handler`]: dispatching::DispatcherBuilder::enable_ctrlc_handler
