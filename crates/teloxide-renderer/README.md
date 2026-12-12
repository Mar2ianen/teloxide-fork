# teloxide-renderer

Rich-text rendering (HTML and Markdown) for
[teloxide](https://github.com/Mar2ianen/teloxide-fork) message entities:
entity-aware escaping, formatting and text extraction over Telegram
message entities.

Extracted from `teloxide::utils` into its own crate; the `teloxide`
crate re-exports these modules from `teloxide::utils::{html, markdown,
render}` for compatibility, so existing import paths keep working.
New code may depend on this crate directly — it needs only
`teloxide-core` types.
