## Cargo features

| Feature              | Description |
|----------------------|-------------|
| `webhooks`           | Enables general webhook utilities (almost useless on its own). |
| `webhooks-axum`      | Enables webhook implementation based on axum framework. |
| `macros`             | Re-exports macros from [`telorite-macros`]. |
| `ctrlc_handler`      | Enables the [`DispatcherBuilder::enable_ctrlc_handler`] function (**enabled by default**). |
| `throttle`           | Enables the [`Throttle`](adaptors::Throttle) bot adaptor. |
| `cache-me`           | Enables the [`CacheMe`](adaptors::CacheMe) bot adaptor. |
| `trace-adaptor`      | Enables the [`Trace`](adaptors::Trace) bot adaptor. |
| `erased`             | Enables the [`ErasedRequester`](adaptors::ErasedRequester) bot adaptor. |
| `full`               | Enables all the features except `nightly`. |
| `nightly`            | Enables nightly-only features (see the [`telorite-core` features]). |
| `native-tls`         | Enables the [`native-tls`] TLS implementation (**enabled by default**). |
| `rustls`             | Enables the [`rustls`] TLS implementation. |
| `rustls-native-roots` | Alias of `rustls`: reqwest 0.13 `rustls` already verifies via the platform verifier (OS native roots). |
| `redis-storage`      | Enables the [Redis] storage support for dialogues. |
| `sqlite-storage-nativetls`     | Enables the [Sqlite] storage support for dialogues (depends on `native-tls`). |
| `sqlite-storage-rustls`     | Enables the [Sqlite] storage support for dialogues (depends on `rustls`, conflicts with `sqlite-storage-nativetls`). |
| `cbor-serializer`    | Enables the [CBOR] serializer for dialogues. |
| `bincode-serializer` | Enables the [Bincode] serializer for dialogues. |
| `drafter`            | Enables asynchronous latest-wins preview/final delivery with Telegram Drafter backends. |
| `star-transaction-stream` | Enables `BotMessagesExt::try_iter_star_transactions` for reporting pagination errors. |
| `rich-text`          | Opts into the semantic Rich Text pipeline with HTML, developer Markdown and LLM Markdown frontends, shared time/link/emoji bindings and policies. The canonical API is under `utils::rich_text`. |
| `time-rendering`     | Feature-level compatibility alias for `rich-text`; formatter source compatibility is not promised after the semantic Rich Text API migration. |

[Redis]: https://redis.io/
[Sqlite]: https://www.sqlite.org/
[CBOR]: https://en.wikipedia.org/wiki/CBOR
[Bincode]: https://github.com/servo/bincode
[`telorite-macros`]: https://github.com/Telorite/telorite/tree/next/crates/teloxide-macros
[`native-tls`]: https://docs.rs/native-tls
[`rustls`]: https://docs.rs/rustls
[`telorite-core` features]: https://github.com/Telorite/telorite/blob/next/crates/teloxide-core/src/lib.rs

[`DispatcherBuilder::enable_ctrlc_handler`]: dispatching::DispatcherBuilder::enable_ctrlc_handler
