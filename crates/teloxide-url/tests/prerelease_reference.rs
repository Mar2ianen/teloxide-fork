//! Offline compatibility checks for Telegram's documented message routes
//! (https://core.telegram.org/api/links#message-links), plus builder invariants.

use teloxide_url::{
    bot_start_url, message_url_username, normalize_telegram_url, parse_telegram_link,
    parse_telegram_link_with_config, profile_url, share_url, BotStartKind, TelegramLink,
    TelegramLinkConfig, TelegramPeer,
};

#[test]
fn documented_message_spellings_have_the_same_typed_meaning() {
    // Official Telegram examples describe both query- and path-style thread
    // references; the typed model keeps these in separate fields.
    for (peer, prefix, alternate, query) in [
        (
            TelegramPeer::Username("sample_bot".into()),
            "https://t.me/Sample_Bot",
            "https://Sample_Bot.t.me",
            "tg://resolve?domain=Sample_Bot&post=17",
        ),
        (
            TelegramPeer::ChatId(-1_000_000_000_345),
            "https://t.me/c/345",
            "https://telegram.me/c/345",
            "tg://privatepost?channel=345&post=17",
        ),
    ] {
        let expected = TelegramLink::Message {
            peer: peer.clone(),
            message_id: 17,
            topic_id: None,
            comment_id: Some(5),
            thread_id: Some(9),
        };
        let variants = [
            format!("{prefix}/17?thread=9&comment=5#preview"),
            format!("{alternate}/17?comment=5&thread=9"),
            format!("{query}&thread=9&comment=5#preview"),
        ];
        for input in variants {
            assert_eq!(parse_telegram_link(&input).as_ref(), Some(&expected), "{input}");
            let normalized = normalize_telegram_url(&input).unwrap();
            assert_eq!(parse_telegram_link(&normalized).as_ref(), Some(&expected), "{input}");
            assert_eq!(normalize_telegram_url(&normalized).as_deref(), Some(normalized.as_str()));
        }

        let topic = TelegramLink::Message {
            peer,
            message_id: 17,
            topic_id: Some(9),
            comment_id: Some(5),
            thread_id: None,
        };
        assert_eq!(parse_telegram_link(&format!("{prefix}/9/17?comment=5#preview")), Some(topic));
    }
}

#[test]
fn path_builders_refuse_names_that_are_tme_routes() {
    for name in [
        "c",
        "JOINCHAT",
        "Login",
        "oAuth",
        "addstickers",
        "addemoji",
        "proxy",
        "socks",
        "iv",
        "boost",
        "invoice",
        "giftcode",
    ] {
        assert!(profile_url(name).is_none(), "{name}");
        assert!(message_url_username(name, 17, None, None, None).is_none(), "{name}");
        assert!(bot_start_url(name, &BotStartKind::Start, "hello", None).is_none(), "{name}");
        assert!(
            bot_start_url(name, &BotStartKind::StartApp, "hello", Some("app")).is_none(),
            "{name}"
        );

        // Query-form resolve does not route on the username segment;
        // normalizing it must not change its typed meaning.
        let original = format!("tg://resolve?domain={name}");
        assert_eq!(normalize_telegram_url(&original).as_deref(), Some(original.as_str()));
        assert_eq!(
            parse_telegram_link(&original),
            Some(TelegramLink::Profile { username: name.to_ascii_lowercase() })
        );
    }
    assert!(bot_start_url("share", &BotStartKind::StartApp, "hello", Some("URL")).is_none());
    assert!(bot_start_url("sample_bot", &BotStartKind::StartApp, "hello", Some("URL")).is_some());
}

#[test]
fn share_builder_bounds_the_encoded_url_not_just_the_target() {
    // Query-form serialization expands these ordinary multilingual paths.
    let prefix = "https://example.org/";
    let short = format!("{prefix}{}", "é".repeat(673));
    let oversized_after_encoding = format!("{prefix}{}", "é".repeat(674));

    let encoded = share_url(&short).expect("final URL remains below the parser limit");
    assert_eq!(
        parse_telegram_link(encoded.as_str()),
        Some(TelegramLink::Share { url: Some(short) })
    );
    assert!(share_url(&oversized_after_encoding).is_none());
}

#[test]
fn documented_share_aliases_preserve_the_existing_target_contract() {
    let target = "https://example.org/café?q=a+b#section";
    let expected = TelegramLink::Share { url: Some(target.into()) };
    let canonical = share_url(target).unwrap().to_string();
    let query = "url=https%3A%2F%2Fexample.org%2Fcaf%C3%A9%3Fq%3Da%2Bb%23section&text=Note";
    for base in [
        "https://t.me/share",
        "https://t.me/share/url",
        "https://t.me/share/url/",
        "https://t.me/msg/url",
        "https://telegram.me/SHARE",
        "https://telegram.dog/msg/url",
        "https://www.t.me/share",
        "https://msg.t.me/url",
        "tg://msg_url",
        "tg://share",
    ] {
        let raw = format!("{base}?{query}#preview");
        assert_eq!(parse_telegram_link(&raw), Some(expected.clone()), "{raw}");
        let normalized = normalize_telegram_url(&raw).unwrap();
        assert_eq!(normalized, canonical, "{raw}");
        assert_eq!(parse_telegram_link(&normalized), Some(expected.clone()), "{raw}");
        assert_eq!(normalize_telegram_url(&normalized), Some(normalized));
    }

    let custom = format!("https://telegram-fixture.example/share?{query}");
    assert!(parse_telegram_link(&custom).is_none(), "default namespace stays unchanged");
    let config = TelegramLinkConfig::new(["telegram-fixture.example"]);
    assert_eq!(parse_telegram_link_with_config(&custom, &config), Some(expected));
}

#[test]
fn share_aliases_do_not_take_over_existing_profiles_start_links_or_other_paths() {
    assert_eq!(
        parse_telegram_link("https://t.me/share"),
        Some(TelegramLink::Profile { username: "share".into() })
    );
    for raw in [
        "https://t.me/share?url=",
        "https://t.me/share?start=hello&url=https%3A%2F%2Fexample.org",
        "https://t.me/msg/url",
        "https://t.me/msg/url?startapp=hello&url=https%3A%2F%2Fexample.org",
        "https://t.me/msg/url/extra?url=https%3A%2F%2Fexample.org",
    ] {
        assert!(!matches!(parse_telegram_link(raw), Some(TelegramLink::Share { .. })), "{raw}");
    }
    assert_eq!(
        parse_telegram_link("https://t.me/share/url"),
        Some(TelegramLink::Share { url: None })
    );
}
