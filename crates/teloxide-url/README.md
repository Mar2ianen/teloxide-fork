# telorite-url

Canonical Telegram URL semantics for Telorite: WHATWG URL parsing,
Telegram deep-link classification and builders (`t.me`, `telegram.me`,
`telegram.dog`, configured prefixes, `tg://`), and bounded plain-text
extraction of URLs, e-mail addresses, mentions, hashtags, cashtags and
bot commands — with no `linkify` dependency.

```rust
use teloxide_url::{find, parse_telegram_link};

let found = find("see @alice https://t.me/alice/42 and /start@some_bot");
assert_eq!(found.len(), 3);

let link = parse_telegram_link("https://alice.t.me/123?comment=7");
```

Leaf crate by design: the only dependency is the WHATWG `url` crate. No
`telorite`, no `telorite-core`, no network, no DNS. Typed `MessageEntity`
and RichMessage adapters live above this leaf in `telorite-core`
(`teloxide_core::types::{extract_from_message, extract_text_entities}`).

`parse_telegram_link` is syntax only: it never resolves usernames, invite
hashes or membership. Semantics are pinned to TDLib's `LinkManager` and
`find_entities` behavior; the full policy — schemes, hosts, ports,
punycode/IDNA, fragments, percent-decoding, username layers, round-trip
exceptions, and the differential-testing record — is in
[`SPEC.md`](SPEC.md).

Inputs are bounded (32 KiB text, 4096-byte URLs, 64 results). Telegram
invite and bot deep-link parameters may carry sensitive tokens; avoid
logging raw values.
