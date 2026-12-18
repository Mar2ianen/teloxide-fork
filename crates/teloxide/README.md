# Telorite

**A Rust framework for Telegram bots, based on [Teloxide](https://github.com/teloxide/teloxide).**

Start with one async handler. As your bot grows, compose typed routing,
persistent state and outbound scheduling instead of rewriting how it receives
updates and sends replies.

[Quick start](#quick-start) · [Bot guide](https://github.com/Telorite/telorite/blob/next/docs/BOT_GUIDE.md) · [Examples](https://github.com/Telorite/telorite/tree/next/crates/teloxide/examples) · [Bot API 10.5 audit](https://github.com/Telorite/telorite/blob/next/docs/bot-api-10.5/README.md) · [Русский](https://github.com/Telorite/telorite/blob/next/README.ru.md)

## Quick start

Create a bot with [@BotFather](https://t.me/BotFather), then run `cargo new my_bot`.
Telorite requires Rust **1.94 or newer**. Add the dependencies below to your new project:

```toml
[dependencies]
telorite = { git = "https://github.com/Telorite/telorite", rev = "29b84d89cd8d0c849ea67b2442951132d20329ce" }
tokio = { version = "1.39", features = ["macros", "rt-multi-thread"] }
```

Put this in `src/main.rs`. Send the bot a message and it will roll a die in reply.

```rust,no_run
use telorite::prelude::*;

#[tokio::main]
async fn main() {
    telorite::repl(Bot::from_env(), |bot: Bot, msg: Message| async move {
        bot.send_dice(msg.chat.id).await?;
        Ok(())
    })
    .await;
}
```

Set `TELOXIDE_TOKEN` in your environment, then run `cargo run`. Keep your
token out of source control. The [bot guide](https://github.com/Telorite/telorite/blob/next/docs/BOT_GUIDE.md#getting-started)
has setup instructions for Linux, macOS and Windows.

This installs the fork from an immutable Git revision, not from crates.io.
The upstream `teloxide` package is a different distribution.

## What you can build with it

- **Telegram Bot API 10.5.** Typed requests and updates, with the [API audit](https://github.com/Telorite/telorite/blob/next/docs/bot-api-10.5/README.md) documenting coverage and differences.
- **Composable dispatch.** Use polling or webhooks, route updates through [dptree](https://github.com/Telorite/telorite/blob/next/DPTREE_GUIDE.md), and add [typed commands](https://github.com/Telorite/telorite/blob/next/docs/BOT_GUIDE.md#commands) with the `macros` feature.
- **Explicit outbound scheduling.** Use an [`OutboundQueue`](https://github.com/Telorite/telorite/blob/next/docs/OUTBOUND_SCHEDULER.md) to share rate-limit budgets across requesters. Ordinary `Bot` requests do not opt in automatically.
- **Rich text and draft replies.** Opt into the [HTML and Markdown rendering pipeline](https://github.com/Telorite/telorite/blob/next/docs/RICH_TEXT.md) or [asynchronous draft delivery](https://github.com/Telorite/telorite/blob/next/docs/BOT_GUIDE.md#optional-runtime-features) when you need them.

### Dialogues management

[Dialogue storage](https://github.com/Telorite/telorite/blob/next/docs/BOT_GUIDE.md#dialogues-management) keeps a conversation's state
between updates. [Storage V2](https://github.com/Telorite/telorite/tree/next/crates/teloxide-storage) is
a separate scoped KV API for application state, with conditional writes and
leases. The [statistics crate](https://github.com/Telorite/telorite/tree/next/crates/teloxide-statistics)
is experimental in 0.21.

## Platforms and releases

**Linux is Tier 1.** macOS, Windows, FreeBSD and WASM are Tier 2, with
[release-only platform checks](https://github.com/Telorite/telorite/blob/next/docs/development/release.md#required-release-platform-checks).
The [Workers experiment](https://github.com/Telorite/telorite/tree/next/experiments/cloudflare-tokio)
runs selected scenarios in Workerd. Plain WASM has separate runtime controls;
neither establishes full native Dispatcher parity.

[Releases](https://github.com/Telorite/telorite/releases) · [Migration guide](https://github.com/Telorite/telorite/blob/next/MIGRATION_GUIDE.md) · [Package names and aliases](https://github.com/Telorite/telorite/blob/next/docs/releases/telorite-packaging.md)

## Community

Telorite builds on the work of the [Teloxide project](https://github.com/teloxide/teloxide)
and its contributors. We welcome contributions in English and Russian.

[Contributing](https://github.com/Telorite/telorite/blob/next/CONTRIBUTING.md) · [Support](https://github.com/Telorite/telorite/blob/next/SUPPORT.md) · [Security](https://github.com/Telorite/telorite/security/policy) · [MIT license](https://github.com/Telorite/telorite/blob/next/LICENSE)
