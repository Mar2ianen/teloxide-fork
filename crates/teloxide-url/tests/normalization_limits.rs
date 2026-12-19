use teloxide_url::{
    normalize_url, parse_telegram_link, parse_telegram_link_with_config, parse_url, TelegramLink,
    TelegramLinkConfig, MAX_URL_BYTES,
};

#[test]
fn normalization_admits_only_reparseable_boundary_results() {
    // All raw inputs are legal and short enough. Unicode expansion in a path
    // or query, or the implicit scheme alone, can push the result over budget.
    for (prefix, value, expanded_len) in [
        ("https://example.org/", "é", 6),
        ("https://example.org/?q=", "🌍", 12),
        ("example.org/", "a", 1),
    ] {
        let added_scheme = if prefix.starts_with("https://") { 0 } else { "https://".len() };
        for limit in [MAX_URL_BYTES - 1, MAX_URL_BYTES, MAX_URL_BYTES + 1] {
            let remaining = limit - prefix.len() - added_scheme;
            let raw = format!(
                "{prefix}{}{}",
                value.repeat(remaining / expanded_len),
                "a".repeat(remaining % expanded_len)
            );
            assert!(raw.len() <= MAX_URL_BYTES);
            assert_eq!(parse_url(&raw).unwrap().as_str().len(), limit);
            match normalize_url(&raw) {
                Some(first) => {
                    assert!(limit <= MAX_URL_BYTES);
                    assert_eq!(first.as_str().len(), limit);
                    assert_eq!(normalize_url(first.as_str()), Some(first));
                }
                None => assert!(limit > MAX_URL_BYTES),
            }
        }
    }
}

#[test]
fn normalization_checks_the_size_after_fragment_removal() {
    let raw = format!("https://example.org/path#{}", "é".repeat(700));
    assert!(parse_url(&raw).unwrap().as_str().len() > MAX_URL_BYTES);
    let normalized = normalize_url(&raw).unwrap();
    assert_eq!(normalized.as_str(), "https://example.org/path");
    assert_eq!(normalize_url(normalized.as_str()), Some(normalized));
}

#[test]
fn emoji_fragment_obeys_trimmed_input_byte_limit() {
    let prefix = "tg://emoji?id=42#";
    let config = TelegramLinkConfig::default();
    for suffix in ["x", "é", "🌍"] {
        for limit in [MAX_URL_BYTES - 1, MAX_URL_BYTES, MAX_URL_BYTES + 1] {
            let bytes = limit - prefix.len();
            let raw = format!(
                "  {prefix}{}{}  ",
                suffix.repeat(bytes / suffix.len()),
                "x".repeat(bytes % suffix.len())
            );
            assert_eq!(raw.trim().len(), limit);
            let expected =
                (limit <= MAX_URL_BYTES).then_some(TelegramLink::CustomEmojiFallback { id: 42 });
            assert_eq!(parse_telegram_link(&raw), expected);
            assert_eq!(parse_telegram_link_with_config(&raw, &config), expected);
        }
    }
}
