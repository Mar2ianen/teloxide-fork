//! Fuzz targets for the `teloxide-url` leaf (#215).
//!
//! Local intensive runs: `cargo fuzz run teloxide_url -- -max_total_time=<secs>`
//! (CI keeps only a compile leg and the bounded differential/property
//! suites; see `crates/teloxide-url/SPEC.md`).

#![no_main]

use libfuzzer_sys::fuzz_target;
use teloxide_url::{
    find, normalize_telegram_url, normalize_url, parse_telegram_link, parse_telegram_link_with_config,
    parse_url, utf16_range, TelegramLinkConfig,
};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    // Extraction must never panic and must keep spans on char boundaries.
    let found = find(text);
    assert!(found.len() <= 64);
    for f in &found {
        if let Some(span) = &f.span {
            assert!(text.is_char_boundary(span.start));
            assert!(text.is_char_boundary(span.end));
            assert_eq!(&text[span.clone()], f.value.as_str());
        }
    }
    let _ = parse_url(text);
    if let Some(url) = normalize_url(text) {
        let again = normalize_url(url.as_str()).expect("normalized form parses");
        assert_eq!(again.as_str(), url.as_str(), "normalize must be idempotent");
    }
    let _ = parse_telegram_link(text);
    let _ = parse_telegram_link_with_config(text, &TelegramLinkConfig::new(["extra.example"]));
    if let Some(normalized) = normalize_telegram_url(text) {
        let twice = normalize_telegram_url(&normalized).expect("canonical form re-parses");
        assert_eq!(twice, normalized, "telegram normalization must be idempotent");
    }
    for offset in [0usize, 1, 2, 7, 32] {
        for length in [0usize, 1, 2, 7, 32] {
            if let Some(range) = utf16_range(text, offset, length) {
                assert!(text.is_char_boundary(range.start));
                assert!(text.is_char_boundary(range.end));
            }
        }
    }
});
