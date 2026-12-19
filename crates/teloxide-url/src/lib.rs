//! Canonical Telegram URL semantics — the single authority for Telegram
//! link parsing, classification, building and plain-text extraction in the
//! Teloxide workspace (#215).
//!
//! Leaf crate: depends only on the WHATWG `url` crate. No `teloxide`,
//! no `teloxide-core`, no `linkify`, no network, no DNS. Typed entity and
//! RichMessage adapters live above this leaf (in `teloxide-core`, which
//! owns those types) and delegate to the functions here.
//!
//! Policy (schemes, hosts, ports, punycode/IDNA, fragments, percent
//! decoding, username validity layers, round-trip exceptions and the
//! pinned-TDLib differential result) is specified in `SPEC.md` at the
//! crate root and enforced by the test suites in `tests/`.

mod extract;
mod telegram;
mod tlds;
mod url_prefix_policy;

pub use extract::{
    find, find_urls, is_email_address, normalize_url, parse_url, parse_whatwg_url, utf16_range,
    Found, Kind, Source, MAX_ITEMS, MAX_TEXT_BYTES, MAX_URL_BYTES,
};
pub use telegram::{
    bot_start_url, custom_emoji_url, escape_path_segment, escape_query_value, invite_url,
    is_valid_start_parameter, is_valid_telegram_username, joinchat_url, message_url_username,
    normalize_telegram_url, parse_custom_emoji_uri, parse_telegram_link,
    parse_telegram_link_with_config, private_message_url, privatepost_url, profile_url,
    resolve_post_url, share_url, story_url, time_url, user_id_url, user_mention_url, BotStartKind,
    TelegramLink, TelegramLinkConfig, TelegramPeer, TG_CUSTOM_EMOJI_MARKDOWN_SUFFIX,
    TG_CUSTOM_EMOJI_PREFIX, TG_TIME_PREFIX, TG_USER_MENTION_HTML_PREFIX,
    TG_USER_MENTION_MARKDOWN_SUFFIX, TG_USER_MENTION_PREFIX,
};
