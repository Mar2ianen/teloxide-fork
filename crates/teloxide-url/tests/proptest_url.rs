//! Property tests (lightweight CI configuration: default proptest case
//! counts). Intensive local campaigns should raise the case count via
//! `PROPTEST_CASES` and use the cargo-fuzz targets; minimized failures
//! from those runs belong in `differential_417.rs` / unit tests.

use proptest::prelude::*;
use teloxide_url::{
    bot_start_url, custom_emoji_url, find, is_valid_telegram_username, message_url_username,
    normalize_url, parse_telegram_link, parse_url, private_message_url, profile_url, story_url,
    user_id_url, utf16_range, BotStartKind, TelegramLink, TelegramPeer,
};

fn valid_username() -> impl Strategy<Value = String> {
    "[a-zA-Z][a-zA-Z0-9_]{3,30}".prop_filter("must satisfy the link-domain username rules", |s| {
        is_valid_telegram_username(s)
    })
}

fn positive_id() -> impl Strategy<Value = i32> {
    1..=1_000_000_000i32
}

fn opt_positive_id() -> impl Strategy<Value = Option<i32>> {
    prop::option::of(positive_id())
}

proptest! {
    #[test]
    fn arbitrary_input_never_panics(text in any::<String>()) {
        let found = find(&text);
        prop_assert!(found.len() <= 64);
        let mut prev_end = 0usize;
        for f in &found {
            if let Some(span) = &f.span {
                prop_assert!(text.is_char_boundary(span.start), "start boundary");
                prop_assert!(text.is_char_boundary(span.end), "end boundary");
                prop_assert!(span.start >= prev_end, "sorted non-overlapping");
                prop_assert_eq!(&text[span.clone()], f.value.as_str());
                prev_end = span.end;
            }
        }
        let _ = parse_telegram_link(&text);
        let _ = parse_url(&text);
    }

    #[test]
    fn normalize_is_idempotent(text in any::<String>()) {
        if let Some(url) = normalize_url(&text) {
            let again = normalize_url(url.as_str()).expect("normalized form re-parses");
            prop_assert_eq!(again.as_str(), url.as_str());
            prop_assert!(again.fragment().is_none());
        }
    }

    #[test]
    fn utf16_range_only_on_boundaries(
        text in any::<String>(),
        offset in 0..64usize,
        length in 0..64usize,
    ) {
        if let Some(range) = utf16_range(&text, offset, length) {
            prop_assert!(text.is_char_boundary(range.start));
            prop_assert!(text.is_char_boundary(range.end));
        }
    }

    #[test]
    fn profile_round_trip(username in valid_username()) {
        let url = profile_url(&username).expect("valid username builds");
        prop_assert_eq!(
            parse_telegram_link(url.as_str()),
            Some(TelegramLink::Profile { username: username.to_ascii_lowercase() })
        );
    }

    #[test]
    fn message_round_trip(
        username in valid_username(),
        message_id in positive_id(),
        topic_id in opt_positive_id(),
        comment_id in opt_positive_id(),
        thread_id in opt_positive_id(),
    ) {
        let url = message_url_username(&username, message_id, topic_id, comment_id, thread_id)
            .expect("valid message link builds");
        prop_assert_eq!(
            parse_telegram_link(url.as_str()),
            Some(TelegramLink::Message {
                peer: TelegramPeer::Username(username.to_ascii_lowercase()),
                message_id,
                topic_id,
                comment_id,
                thread_id,
            })
        );
    }

    #[test]
    fn private_message_round_trip(
        bare in 1..1_000_000_000_000i64,
        message_id in positive_id(),
        topic_id in opt_positive_id(),
        comment_id in opt_positive_id(),
        thread_id in opt_positive_id(),
    ) {
        let url = private_message_url(bare, message_id, topic_id, comment_id, thread_id)
            .expect("valid private link builds");
        prop_assert_eq!(
            parse_telegram_link(url.as_str()),
            Some(TelegramLink::Message {
                peer: TelegramPeer::ChatId(-1_000_000_000_000 - bare),
                message_id,
                topic_id,
                comment_id,
                thread_id,
            })
        );
    }

    #[test]
    fn bot_start_round_trip(
        username in valid_username(),
        payload in "[A-Za-z0-9_-]{1,64}",
    ) {
        let url = bot_start_url(&username, &BotStartKind::Start, &payload, None)
            .expect("valid start link builds");
        prop_assert_eq!(
            parse_telegram_link(url.as_str()),
            Some(TelegramLink::BotStart {
                username: username.to_ascii_lowercase(),
                kind: BotStartKind::Start,
                payload,
                app: None,
            })
        );
    }

    #[test]
    fn id_urls_round_trip(id in 1..u64::MAX) {
        let url = user_id_url(id).unwrap();
        prop_assert_eq!(parse_telegram_link(url.as_str()), Some(TelegramLink::UserId(id)));
        let emoji = custom_emoji_url(id).unwrap();
        prop_assert_eq!(
            parse_telegram_link(emoji.as_str()),
            Some(TelegramLink::CustomEmojiFallback { id })
        );
    }

    #[test]
    fn story_round_trip(username in valid_username(), story_id in positive_id()) {
        let url = story_url(&username, story_id).unwrap();
        prop_assert_eq!(
            parse_telegram_link(url.as_str()),
            Some(TelegramLink::Story { username: username.to_ascii_lowercase(), story_id })
        );
    }
}
