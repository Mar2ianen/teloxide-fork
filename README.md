# Telorite

**A typed Rust framework for Telegram bots.** The Telorite-maintained fork
of [upstream teloxide](https://github.com/teloxide/teloxide) supports polling,
webhooks, typed commands and pluggable dialogue storage.

[Telorite](https://github.com/Telorite) · [CI](https://github.com/Telorite/telorite/actions/workflows/ci.yml) · [Русский](https://github.com/Telorite/telorite/blob/next/README.ru.md) · [Bot API 10.5 audit](https://github.com/Telorite/telorite/blob/next/docs/bot-api-10.5/README.md) · [MIT](https://github.com/Telorite/telorite/blob/next/LICENSE)

**Status:** this README follows `next` (Rust 1.94). Bot API 10.5 coverage is
documented in the audit above. A workspace version or Git tag is not a claim
that the upstream crates.io package contains this fork's features; use an
explicitly reviewed fork revision.

[**Experimental: `telorite-statistics`**](https://github.com/Telorite/telorite/blob/next/crates/teloxide-statistics/README.md).
The separate statistics crate is available for evaluation in the 0.21 line.
This is not a production-stability guarantee; pin a reviewed revision if you
use it.

For tagged prereleases, see [teloxide 0.21.0-rc.2](https://github.com/Telorite/telorite/releases/tag/v0.21.0-rc.2)
and the separate [teloxide-core 0.17.0-rc.3](https://github.com/Telorite/telorite/releases/tag/core-v0.17.0-rc.3).
The Git examples below pin a reviewed pre-release commit from `next`, not a release tag or a published crate version.

## Package names for this fork

The fork's crates.io namespace uses `telorite` and `telorite-*`, distinct from
the upstream `teloxide` packages. The facade's canonical Rust import is
`telorite`. If you prefer to keep existing `teloxide::` imports, use a Cargo
dependency alias such as `teloxide = { package = "telorite", version = "…" }`
with a version that has actually been published. The supporting crates retain
their existing Rust library identifiers; use explicit Cargo aliases for
existing imports when needed. This change does not itself publish any crates.
See the [package transition](https://github.com/Telorite/telorite/blob/next/docs/releases/telorite-packaging.md) for all package names and the release order.

## Highlights

 - **Declarative design.** Telorite is based upon [`dptree`], a functional [chain of responsibility] pattern that allows you to express pipelines of message processing in a highly declarative and extensible style.

[`dptree`]: https://github.com/Telorite/dptree
[chain of responsibility]: https://en.wikipedia.org/wiki/Chain-of-responsibility_pattern

 - **Feature-rich.** You can use both long polling and webhooks, configure an underlying HTTPS client, set a custom URL of a Telegram API server, do graceful shutdown, and much more.

 - **Simple dialogues.** Our dialogues subsystem is simple and easy-to-use, and, furthermore, is agnostic of how/where dialogues are stored. For example, you can simply replace one line to achieve [persistence]. Out-of-the-box storages include [Redis] and [Sqlite].

[persistence]: https://en.wikipedia.org/wiki/Persistence_(computer_science)
[Redis]: https://redis.io/
[Sqlite]: https://www.sqlite.org

 - **Strongly typed commands.** Define bot commands as an `enum` and Telorite will parse them automatically — just like JSON structures in [`serde-json`] and command-line arguments in [`structopt`].

[`structopt`]: https://github.com/TeXitoi/structopt
[`serde-json`]: https://github.com/serde-rs/json

## WebAssembly and Cloudflare Workers

The `next` branch has an [experimental Cloudflare Workers build](https://github.com/Telorite/telorite/tree/next/experiments/cloudflare-tokio).
It uses a separate, single-threaded Emscripten/Tokio workspace. CI runs
the compiled Worker in local workerd: real Telorite Bot requests go to
a Bot API fixture, and typed webhook updates are routed via dptree.
The probes cover `getMe`, text and Rich/HTML, callbacks, edits, memory
uploads, and persistence across a restart with a SQLite-backed Durable
Object.

This does not change native defaults or claim production Workers support.
There is no live Telegram test or full Dispatcher parity. Path/reader
uploads are not supported by this adapter. Durable Object SQLite is not
D1 or the native dialogue store. The separate `wasm32-unknown-unknown`
probe executes Storage V2 byte/CAS operations and portable auth with
`storage` enabled, without the native drivers.

## Optional runtime features

This fork includes opt-in application layers that stay outside the default Telegram transport:

- `drafter` provides asynchronous latest-wins preview delivery, shared rate limiting, native-draft and edit-in-place backends, segment commits, finalization, abort cleanup, delivery certainty and update-driven Stop control
- `rich-text` provides the shared semantic Rich Text pipeline: HTML, developer Markdown and LLM Markdown frontends with bound links, custom emoji and time normalization
- `time-rendering` is a feature-level compatibility alias that also enables the Rich Text pipeline; the former formatter API was replaced by the shared semantic API
- the outbound scheduler is available through `OutboundQueue` and `Bot::outbound(queue)`; it is opt-in and does not change ordinary `Bot` request behavior

### Outbound scheduler

The scheduler is explicit and opt-in. It can be shared by every requester that
should use the same admission and rate-limit budget:

```rust,no_run
use telorite::{outbound::{OutboundQueue, OutboundSettings}, prelude::*};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let queue = OutboundQueue::new_spawn(OutboundSettings::default())?;
    let bot = Bot::from_env().outbound(queue);

    bot.send_message("scheduled request").chat_id(ChatId(1)).await?;
    Ok(())
}
```

The `rich-text` context is shared by all three frontends and contains both
`TimeBindings` and `RichTextBindings`. Use `RichTextRenderContext::for_developer`
for strict template validation or `for_llm` for readable diagnostics and
fallbacks. Parsed frontends expose `known_extension_end_points`; these are
parser landmarks, not safe message-segmentation boundaries.

Enable only the layer an application needs:

```toml
telorite = { git = "https://github.com/Telorite/telorite", rev = "b89ae1099604fe0d4de3c484c84c33efed8f7d84", features = ["macros", "drafter", "rich-text"] }
```

The Drafter example requires the feature explicitly:

```bash
TELOXIDE_TOKEN=... TELOXIDE_USER_ID=... \
cargo run -p telorite --features drafter --example drafter
```

The canonical semantic API is under `telorite::utils::rich_text`. The
`time-rendering` feature remains as a feature-level compatibility alias, but
the former time-only formatter constructors and methods were replaced by the
shared semantic API. For the full public API and feature matrix see
[`crates/teloxide/src/features.md`](https://github.com/Telorite/telorite/blob/next/crates/teloxide/src/features.md).
The implementation-specific delivery contract is documented in the Drafter
module rustdoc and the time renderer API docs.

### Telegram Bot API 10.5

The 0.21.0-rc.2 candidate includes Bot API 10.5: bot settings via `setMySettings`,
the `BotFullInfo` response from `getMe`, invited-user write-access events and
expandable rich quotes containing arbitrary blocks. See the
[official-source audit](https://github.com/Telorite/telorite/blob/next/docs/bot-api-10.5/README.md) and
[migration notes](https://github.com/Telorite/telorite/blob/next/MIGRATION_GUIDE.md#bot-api-105).

### Telegram Bot API 10.4

Bot API 10.4 adds HTML widgets and query updates, shared widget state, TON wallet
cards and transfers, callback-only ephemeral replies, rich quotes, share themes
and new gift methods. See the [official-source audit](https://github.com/Telorite/telorite/blob/next/docs/bot-api-10.4/README.md)
and [migration notes](https://github.com/Telorite/telorite/blob/next/MIGRATION_GUIDE.md#bot-api-104). The runnable
[`widgets` example](https://github.com/Telorite/telorite/blob/next/crates/teloxide/examples/widgets.rs) includes a sandbox-checkable HTML widget.

The current development line exposes the Bot API 10.5 surface in `teloxide-core`
alongside prior additions such as rich-message buttons and documents, compact
tables, ephemeral message editing, native draft Stop controls, disabled
buttons and the `stopped_message_generation` update. Existing inline-button
code can opt into native styles and custom emojis with builders; rich buttons
can be constructed with `RichMessageButton` and placed with
`InputRichBlockButtons::align`.

For native streaming drafts, enable `drafter` and configure the Stop lifecycle
through the high-level facade:

```rust,no_run
# #[cfg(feature = "drafter")] {
use telorite::{
    drafter::{
        DraftConfig, InProcessRateLimiter, TelegramDraftOptions, TelegramDrafter,
        TelegramSendOptions,
    },
    types::UserId,
    Bot,
};

async fn start_draft(bot: Bot, user_id: UserId) -> Result<(), Box<dyn std::error::Error>> {
    let (drafter, sink) = TelegramDrafter::native_text_with_options(
        bot,
        user_id,
        DraftConfig::default(),
        InProcessRateLimiter::default(),
        TelegramSendOptions::default(),
        TelegramDraftOptions::default()
            .stop_button()
            .preserve_on_stop(),
    )?;
    let _handle = drafter.handle();
    sink.update("streaming preview".to_owned())?;
    Ok(())
}
# }
```

Match a `MessageGenerationStopped` update with the handle and call
`handle.stop()` to run the normal drafter cleanup. See
[`MIGRATION_GUIDE.md`](https://github.com/Telorite/telorite/blob/next/MIGRATION_GUIDE.md) for the full update-handler example.
Ephemeral sends are edited through the dedicated `edit_ephemeral_message_*`
methods; ordinary status-preview backends intentionally use regular message
edits and do not inherit ephemeral parameters.

Native draft constructors accept `UserId`, so a group or channel cannot be
passed to them as a `ChatId`. When selecting a backend from a known chat, use
`TelegramDrafterPolicy::try_mode_for(is_private_chat)`: the safe
`NativeInPrivateStatusInChats` policy falls back to a status preview, while
`NativeOnly` returns `DraftStartError::UnsupportedTarget` for non-private
chats. Drafter observers also receive classified failures through
`DrafterObserver::record_error`; the event contains retry/delivery metadata,
never the raw request error or preview payload.

### Release checks for optional features

Changes to `drafter`, `time-rendering` or `rich-text` should be checked with the pinned formatter and with both feature combinations enabled and disabled:

```bash
cargo +nightly-2026-04-01 fmt --all -- --check
cargo test -p telorite --features "drafter,time-rendering"
cargo test -p telorite --no-default-features --features drafter --lib
cargo test -p telorite --no-default-features --features time-rendering --lib
cargo test -p telorite --no-default-features --features rich-text --lib
cargo check -p telorite --no-default-features
cargo clippy -p telorite --all-targets --features "drafter,rich-text" -- -D warnings
cargo check -p telorite --example drafter --features drafter
```

Applications consuming the fork must pin the full Telorite commit and refresh their lockfile before publishing a release.

## Getting started

 1. [Download Rust](http://rustup.rs/).
 2. Create a new bot using [@Botfather](https://t.me/botfather) to get a token in the format `123456789:blablabla`.
 3. Initialise the `TELOXIDE_TOKEN` environmental variable to your token:
```bash
# Unix-like
$ export TELOXIDE_TOKEN=<Your token here>

# Windows command line
$ set TELOXIDE_TOKEN=<Your token here>

# Windows PowerShell
$ $env:TELOXIDE_TOKEN=<Your token here>
```

 4. Make sure that your Rust compiler is up to date (Telorite currently requires rustc at least version 1.94):
```bash
# If you're using stable
$ rustup update stable
$ rustup override set stable

# If you're using nightly
$ rustup update nightly
$ rustup override set nightly
```

 5. Run `cargo new my_bot`, enter the directory and put these lines into your `Cargo.toml`:
```toml
[dependencies]
telorite = { git = "https://github.com/Telorite/telorite", rev = "b89ae1099604fe0d4de3c484c84c33efed8f7d84", features = ["macros"] }
log = "0.4"
pretty_env_logger = "0.5"
tokio = { version =  "1.39", features = ["rt-multi-thread", "macros"] }
```

The fork-only features are not supplied by the upstream crates.io release. Pin a
full commit when consuming them from an application:

```toml
telorite = { git = "https://github.com/Telorite/telorite", rev = "b89ae1099604fe0d4de3c484c84c33efed8f7d84", features = ["macros", "drafter", "rich-text"] }
```

The `rev` above is an example of a full fork revision, not a floating branch;
applications should update it deliberately together with `Cargo.lock`.

## API overview

### The dices bot

This bot replies with a dice to each received message:

[[`examples/throw_dice.rs`](https://github.com/Telorite/telorite/blob/next/crates/teloxide/examples/throw_dice.rs)]

```rust,no_run
use telorite::prelude::*;

#[tokio::main]
async fn main() {
    pretty_env_logger::init();
    log::info!("Starting throw dice bot...");

    let bot = Bot::from_env();

    telorite::repl(bot, |bot: Bot, msg: Message| async move {
        bot.send_dice(msg.chat.id).await?;
        Ok(())
    })
    .await;
}
```

<div align="center">
    <img src="https://github.com/Telorite/telorite/blob/next/media/throw-dice.gif?raw=true" width="420" />
</div>

### Commands

Commands are strongly typed and defined declaratively, similar to how we define CLI using [structopt] and JSON structures in [serde-json]. The following bot accepts these commands:

 - `/username <your username>`
 - `/usernameandage <your username> <your age>`
 - `/help`

[structopt]: https://docs.rs/structopt/0.3.9/structopt/
[serde-json]: https://github.com/serde-rs/json

[[`examples/command.rs`](https://github.com/Telorite/telorite/blob/next/crates/teloxide/examples/command.rs)]

```rust,no_run
# #[cfg(feature = "macros")] {
use telorite::{prelude::*, utils::command::BotCommands};

#[tokio::main]
async fn main() {
    pretty_env_logger::init();
    log::info!("Starting command bot...");

    let bot = Bot::from_env();

    Command::repl(bot, answer).await;
}

#[derive(BotCommands, Clone)]
#[command(rename_rule = "lowercase", description = "These commands are supported:")]
enum Command {
    #[command(description = "display this text.")]
    Help,
    #[command(description = "handle a username.")]
    Username(String),
    #[command(description = "handle a username and an age.", parse_with = "split")]
    UsernameAndAge { username: String, age: u8 },
}

async fn answer(bot: Bot, msg: Message, cmd: Command) -> ResponseResult<()> {
    match cmd {
        Command::Help => bot.send_message(Command::descriptions().to_string()).chat_id(msg.chat.id).await?,
        Command::Username(username) => {
            bot.send_message(format!("Your username is @{username}.")).chat_id(msg.chat.id).await?
        }
        Command::UsernameAndAge { username, age } => {
            bot.send_message(format!("Your username is @{username} and age is {age}.")).chat_id(msg.chat.id)
                .await?
        }
    };

    Ok(())
}
# }
```

<div align="center">
    <img src="https://github.com/Telorite/telorite/blob/next/media/command.gif?raw=true" width="420" />
</div>

### Dialogues management

A dialogue is typically described by an enumeration where each variant is one possible state of the dialogue. There are also _state handler functions_, which may turn a dialogue from one state to another, thereby forming an [FSM].

[FSM]: https://en.wikipedia.org/wiki/Finite-state_machine

Below is a bot that asks you three questions and then sends the answers back to you:

[[`examples/dialogue.rs`](https://github.com/Telorite/telorite/blob/next/crates/teloxide/examples/dialogue.rs)]

```rust,ignore
use telorite::{dispatching::dialogue::InMemStorage, prelude::*};

type MyDialogue = Dialogue<State, InMemStorage<State>>;
type HandlerResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

#[derive(Clone, Default)]
pub enum State {
    #[default]
    Start,
    ReceiveFullName,
    ReceiveAge {
        full_name: String,
    },
    ReceiveLocation {
        full_name: String,
        age: u8,
    },
}

#[tokio::main]
async fn main() {
    pretty_env_logger::init();
    log::info!("Starting dialogue bot...");

    let bot = Bot::from_env();

    Dispatcher::builder(
        bot,
        Update::filter_message()
            .enter_dialogue::<Message, InMemStorage<State>, State>()
            .branch(dptree::case![State::Start].endpoint(start))
            .branch(dptree::case![State::ReceiveFullName].endpoint(receive_full_name))
            .branch(dptree::case![State::ReceiveAge { full_name }].endpoint(receive_age))
            .branch(
                dptree::case![State::ReceiveLocation { full_name, age }].endpoint(receive_location),
            ),
    )
    .dependencies(dptree::deps![InMemStorage::<State>::new()])
    .enable_ctrlc_handler()
    .build()
    .dispatch()
    .await;
}

async fn start(bot: Bot, dialogue: MyDialogue, msg: Message) -> HandlerResult {
    bot.send_message("Let's start! What's your full name?").chat_id(msg.chat.id).await?;
    dialogue.update(State::ReceiveFullName).await?;
    Ok(())
}

async fn receive_full_name(bot: Bot, dialogue: MyDialogue, msg: Message) -> HandlerResult {
    match msg.text() {
        Some(text) => {
            bot.send_message("How old are you?").chat_id(msg.chat.id).await?;
            dialogue.update(State::ReceiveAge { full_name: text.into() }).await?;
        }
        None => {
            bot.send_message("Send me plain text.").chat_id(msg.chat.id).await?;
        }
    }

    Ok(())
}

async fn receive_age(
    bot: Bot,
    dialogue: MyDialogue,
    full_name: String, // Available from `State::ReceiveAge`.
    msg: Message,
) -> HandlerResult {
    match msg.text().map(|text| text.parse::<u8>()) {
        Some(Ok(age)) => {
            bot.send_message("What's your location?").chat_id(msg.chat.id).await?;
            dialogue.update(State::ReceiveLocation { full_name, age }).await?;
        }
        _ => {
            bot.send_message("Send me a number.").chat_id(msg.chat.id).await?;
        }
    }

    Ok(())
}

async fn receive_location(
    bot: Bot,
    dialogue: MyDialogue,
    (full_name, age): (String, u8), // Available from `State::ReceiveLocation`.
    msg: Message,
) -> HandlerResult {
    match msg.text() {
        Some(location) => {
            let report = format!("Full name: {full_name}\nAge: {age}\nLocation: {location}");
            bot.send_message(report).chat_id(msg.chat.id).await?;
            dialogue.exit().await?;
        }
        None => {
            bot.send_message("Send me plain text.").chat_id(msg.chat.id).await?;
        }
    }

    Ok(())
}
```

<div align="center">
    <img src="https://github.com/Telorite/telorite/blob/next/media/dialogue.gif?raw=true" width="420" />
</div>

[More examples >>](https://github.com/Telorite/telorite/tree/next/crates/teloxide/examples/)

## Testing

- **Tier 1:** Linux is the primary release-validation platform.
- **Tier 2:** macOS, Windows, FreeBSD and WASM have secondary support and testing priority.

See [platform support and actual CI coverage](https://github.com/Telorite/telorite/blob/next/docs/development/testing.md#platform-support-and-testing).

The upstream Teloxide community has made a crate called [`teloxide_tests`](https://github.com/LasterAlex/teloxide_tests) for testing upstream Teloxide bots. This is not a Telorite compatibility claim.

[See some testing examples >>](https://github.com/LasterAlex/teloxide_tests/tree/master/examples)

## Tutorials

 - [_`dptree` starter guide with Telorite_](https://github.com/Telorite/telorite/blob/next/DPTREE_GUIDE.md)
 - [_"Migrating my family finance bot from Python to Rust (teloxide) because I am tired of exceptions (part 1)"_](https://web.archive.org/web/20230130112018/https://trkohler.com/posts/i-migrated-my-family-finance-bot-from-python-to-rust-because-i-am-tired-of-exceptions/) by Troy Köhler.
 - [_"Migrating my family finance bot from Python to Rust (teloxide) [part 2]"_](https://web.archive.org/web/20240529200929/https://trkohler.com/posts/migrating-my-family-finance-bot-from-python-to-rust-teloxide-part-2/) by Troy Köhler.

## FAQ

**Q: Where I can ask questions?**

A:

 - Use [Telorite issues] for fork-specific questions, enhancements and bug reports.
 - See [support] for the scope of the upstream Telegram and GitHub communities.

[Telorite issues]: https://github.com/Telorite/telorite/issues/new/choose
[support]: https://github.com/Telorite/telorite/blob/next/SUPPORT.md

**Q: Do you support the Telegram API for clients?**

A: No, only the bots API.

**Q: Can I use webhooks?**

A: You can! Telorite supports webhooks in `telorite::update_listeners::webhooks`. See how it's used in [`examples/ngrok_ping_pong.rs`](https://github.com/Telorite/telorite/blob/next/crates/teloxide/examples/ngrok_ping_pong.rs) and [`examples/heroku_ping_pong.rs`](https://github.com/Telorite/telorite/blob/next/crates/teloxide/examples/heroku_ping_pong.rs).

**Q: Can I handle both callback queries and messages within a single dialogue?**

A: Yes, see [`examples/purchase.rs`](https://github.com/Telorite/telorite/blob/next/crates/teloxide/examples/purchase.rs).

**Q: How can I organize complex logic?**

A: You can use [`CommonVoiceBot`] as an example of a bot with a nested dialogue structure distributed across different files.

[`CommonVoiceBot`]: https://gitlab.com/alenpaulvarghese/commonvoicebot

**Q: Where can I find a WebApp example?**

A: Check out [@TheAwiteb]'s [WebApp `teloxide` example].

[@TheAwiteb]: https://github.com/TheAwiteb
[WebApp `teloxide` example]: https://gist.github.com/TheAwiteb/8d809b34b619b01e64453bb31dbd8bf4

## Community bots

Feel free to propose your own bot to our collection!

 - [`raine/tgreddit`](https://github.com/raine/tgreddit) — A bot that sends the top posts of your favorite subreddits to Telegram.
 - [`magnickolas/remindee-bot`](https://github.com/magnickolas/remindee-bot) — Telegram bot for managing reminders.
 - [`WaffleLapkin/crate_upd_bot`](https://github.com/WaffleLapkin/crate_upd_bot) — A bot that notifies about crate updates.
 - [`mattrighetti/GroupActivityBot`](https://github.com/mattrighetti/group-activity-bot-rs) — Telegram bot that keeps track of user activity in groups.
 - [`alenpaul2001/AurSearchBot`](https://gitlab.com/alenpaul2001/aursearchbot) — Telegram bot for searching in Arch User Repository (AUR).
 - [`ArtHome12/vzmuinebot`](https://github.com/ArtHome12/vzmuinebot) — Telegram bot for food menu navigate.
 - [`studiedlist/EddieBot`](https://gitlab.com/studiedlist/eddie-bot) — Chatting bot with several entertainment features.
 - [`modos189/tg_blackbox_bot`](https://gitlab.com/modos189/tg_blackbox_bot) — Anonymous feedback for your Telegram project.
 - [`0xNima/spacecraft`](https://github.com/0xNima/spacecraft) — Yet another telegram bot to downloading Twitter spaces.
 - [`0xNima/Twideo`](https://github.com/0xNima/Twideo) — Simple Telegram Bot for downloading videos from Twitter via their links.
 - [`mattrighetti/libgen-bot-rs`](https://github.com/mattrighetti/libgen-bot-rs) — Telegram bot to interface with libgen.
 - [`zamazan4ik/npaperbot-telegram`](https://github.com/zamazan4ik/npaperbot-telegram) — Telegram bot for searching via C++ proposals.
 - [`studentenherz/dlebot`](https://github.com/studentenherz/dlebot) — A bot to query definitions of words from the Spanish Language Dictionary.
 - [`fr0staman/fr0staman_bot`](https://github.com/fr0staman/fr0staman_bot) — Feature rich Telegram game-like bot with pigs 🐽.
 - [`franciscofigueira/transferBot`](https://github.com/franciscofigueira/transferBot) — Telegram bot that notifies of crypto token transfers.

See [the public repositories depending on upstream Teloxide](https://github.com/teloxide/teloxide/network/dependents)

## Contributing

See [`CONRIBUTING.md`](https://github.com/Telorite/telorite/blob/next/CONTRIBUTING.md).

## License

[MIT](https://github.com/Telorite/telorite/blob/next/LICENSE).
