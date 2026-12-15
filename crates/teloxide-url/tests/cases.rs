//! Ported antispam handoff fixtures (inputs from the original
//! `teloxide-url` cases), with expectations updated for the #417 fixes:
//! addressed bot commands keep their recipient, e-mail addresses are a
//! first-class kind, and bracketed IP-literal URLs parse under WHATWG but
//! are not detected by the TDLib-aligned extractor.

use teloxide_url::{
    find, find_urls, parse_telegram_link, parse_url, BotStartKind, Kind, TelegramLink, TelegramPeer,
};

#[test]
fn handoff_cases() {
    let cases: &[(&str, &str)] = &[
        ("basic_https", "Проверь https://example.org/a?b=c"),
        ("bare_domain", "Смотри docs.example.co.uk/path"),
        ("punctuation", "(https://example.org/path), спасибо"),
        ("telegram_mention", "Привет @alice"),
        ("telegram_tag", "#support@mychat"),
        ("telegram_command", "/start@some_bot"),
        ("telegram_cashtag", "$USD"),
        ("telegram_user_link", "https://t.me/alice"),
        ("tg_resolve", "tg://resolve?domain=alice"),
        ("telegram_message_public", "https://t.me/alice/123"),
        ("telegram_message_private", "https://t.me/c/123456/789"),
        ("telegram_message_private_topic", "https://t.me/c/123456/321/789"),
        ("telegram_join", "https://t.me/joinchat/SYNTHETIC_INVITE"),
        ("telegram_plus_ambiguous", "https://t.me/+79991234567"),
        ("telegram_plus_invite", "https://t.me/+SYNTHETIC_TOKEN_NOTREAL"),
        ("telegram_bot_start", "https://t.me/some_bot?start=synthetic"),
        ("telegram_bot_startapp", "https://t.me/some_bot?startapp=synthetic"),
        ("telegram_bot_directapp", "https://t.me/some_bot/app?startapp=synthetic"),
        ("telegram_share_url", "https://t.me/share/url?url=https%3A%2F%2Fexample.org"),
        ("telegram_alias", "https://telegram.dog/alice"),
        ("telegram_subdomain", "https://alice.t.me/123"),
        ("tg_user_id", "tg://user?id=123456789"),
        ("security_host_confusion", "https://t.me.attacker.example/c/123"),
        ("security_userinfo", "https://t.me@evil.example/login"),
        ("security_domain_suffix", "https://notexample.org"),
        ("telegram_reserved", "https://t.me/oauth?startapp=synthetic"),
        ("telegram_fwd", "Ссылка https://t.me/alice/1 и https://example.org"),
        ("tg_login_secret", "tg://login?token=SYNTHETIC_PRIVATE_TOKEN"),
        ("international_domain", "https://пример.рф"),
    ];
    for &(id, text) in cases {
        let refs = find(text);
        let urls = find_urls(text);
        match id {
            "telegram_mention" => assert!(refs.iter().any(|r| r.kind == Kind::Mention), "{id}"),
            "telegram_tag" => assert!(refs.iter().any(|r| r.kind == Kind::Hashtag), "{id}"),
            "telegram_command" => {
                assert!(
                    refs.iter().any(|r| r.kind == Kind::BotCommand && r.value == "/start@some_bot"),
                    "{id}: {refs:?}"
                );
            }
            "telegram_cashtag" => assert!(refs.iter().any(|r| r.kind == Kind::Cashtag), "{id}"),
            "telegram_fwd" => assert_eq!(urls.len(), 2, "{id}"),
            "security_host_confusion" | "security_userinfo" => {
                assert_eq!(urls.len(), 1, "{id}");
                assert!(parse_telegram_link(&urls[0].value).is_none(), "{id}");
            }
            "telegram_message_private" => assert!(
                matches!(
                    parse_telegram_link(text),
                    Some(TelegramLink::Message {
                        peer: TelegramPeer::ChatId(_),
                        topic_id: None,
                        ..
                    })
                ),
                "{id}"
            ),
            "telegram_message_private_topic" => assert!(
                matches!(
                    parse_telegram_link(text),
                    Some(TelegramLink::Message {
                        peer: TelegramPeer::ChatId(_),
                        topic_id: Some(_),
                        ..
                    })
                ),
                "{id}"
            ),
            "telegram_plus_ambiguous" => assert!(
                matches!(parse_telegram_link(text), Some(TelegramLink::AmbiguousPlus { .. })),
                "{id}"
            ),
            "telegram_bot_startapp" | "telegram_bot_directapp" => assert!(
                matches!(
                    parse_telegram_link(text),
                    Some(TelegramLink::BotStart { kind: BotStartKind::StartApp, .. })
                ),
                "{id}"
            ),
            "telegram_join" | "telegram_plus_invite" => assert!(
                matches!(parse_telegram_link(text), Some(TelegramLink::Invite { .. })),
                "{id}"
            ),
            "tg_user_id" => {
                assert!(matches!(parse_telegram_link(text), Some(TelegramLink::UserId(_))), "{id}")
            }
            "tg_login_secret" | "telegram_reserved" => assert!(
                matches!(parse_telegram_link(text), Some(TelegramLink::Reserved { .. })),
                "{id}"
            ),
            "telegram_share_url" => assert!(
                matches!(parse_telegram_link(text), Some(TelegramLink::Share { .. })),
                "{id}"
            ),
            "telegram_message_public" | "telegram_subdomain" => assert!(
                matches!(parse_telegram_link(text), Some(TelegramLink::Message { .. })),
                "{id}"
            ),
            "telegram_user_link" | "telegram_alias" | "tg_resolve" => assert!(
                matches!(parse_telegram_link(text), Some(TelegramLink::Profile { .. })),
                "{id}"
            ),
            _ => assert!(!urls.is_empty(), "url missing for {id}"),
        }
    }
}

#[test]
fn ip_url_parses_but_extractor_matches_tdlib() {
    assert!(parse_url("http://[2001:db8::1]/").is_some());
    assert!(find_urls("http://[2001:db8::1]/").is_empty());
}
