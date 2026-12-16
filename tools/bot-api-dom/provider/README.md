# tba-parser

This is a fork of [ENCRYPTEDFOREVER](https://github.com/ENCRYPTEDFOREVER/tg-bot-api) that is a fork of an amazing project [tg-bot-api](https://github.com/ark0f/tg-bot-api)

The original project is unmaintained, so the we decided to fork it, fix some bugs and prune all of the useless for us stuff. The main goal of this fork is to allow schema checking and rust types checking, but custom_v2.json schema should be true to the original (all other schemas were removed, but if you want you can add them back yourself pretty easily).

## What counts as a Bot API contract

Parse the versioned official documentation, including its type tables and
prose constraints. Do not infer new allowed values, aliases, or parameter types
from successful requests or from server implementation details. Record such
observations separately as compatibility evidence. An observed mismatch in the
other direction is also not a reason to rewrite the documented IR.

For example, the hosted API has accepted `@username` for
`getGameHighScores.chat_id`, but [the official parameter type is Integer](https://core.telegram.org/bots/api#getgamehighscores).
The [maintainer clarified in #1150](https://github.com/tdlib/telegram-bot-api/issues/1150#issuecomment-7769984685)
that undocumented values are not guaranteed. The parser therefore emits
Integer, not Integer-or-String. Conversely, a server rejection does not remove a
documented union from the IR: that conflict belongs in a separate compatibility
record until the documentation changes.

Rust bindings may use typed wrappers and may preserve unknown values received
from Telegram. These are binding and decoding policies, not additions to the
documented outgoing contract.

A required literal or a documented singleton is a constraint, not a default.
A conditional range must retain its scope: the hosted webhook limit is not a
local-server limit, and the Stars and TON price bounds are independent.
A range with a sentinel remains a disjunction; an ephemeral live-location
rule applies only in that context. These IR facts do not implicitly add a
runtime Rust validator or change public Rust types.

## Usage

Just clone the repo and run `cargo run` for the latest schema. The schema will be at `schema/custom_v2.json` If you want schema of an earlier version of the TBA, use web archive link as an argument: `cargo run -- https://web.archive.org/web/20250817052931/https://core.telegram.org/bots/api`

Documentation on the schema can be found at [CUSTOM_SCHEMA.md](CUSTOM_SCHEMA.md).
