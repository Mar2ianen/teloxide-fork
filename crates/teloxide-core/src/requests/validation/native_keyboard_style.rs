// The Bot API server conversion (`get_button_style` in
// telegram-bot-api) ASCII-lowercases the style and accepts these values for
// both ordinary reply and ordinary inline keyboards; "" and "default"
// select the default style. Rich buttons keep their separate contract.
pub(super) const NATIVE_BUTTON_STYLES: &[&str] = &["danger", "success", "primary", "default", ""];

pub(super) fn accepts(style: &str) -> bool {
    NATIVE_BUTTON_STYLES.iter().any(|allowed| allowed.eq_ignore_ascii_case(style))
}

#[cfg(test)]
mod tests {
    use super::accepts;

    #[test]
    fn native_style_is_an_ascii_case_insensitive_exact_token() {
        let expected = |input: &str| {
            matches!(
                input.to_ascii_lowercase().as_str(),
                "" | "default" | "danger" | "success" | "primary"
            )
        };
        for word in ["", "default", "danger", "success", "primary", "link"] {
            for mask in 0..(1usize << word.len()) {
                let text: String = word
                    .bytes()
                    .enumerate()
                    .map(|(i, b)| {
                        if mask & (1 << i) == 0 {
                            b as char
                        } else {
                            b.to_ascii_uppercase() as char
                        }
                    })
                    .collect();
                assert_eq!(accepts(&text), expected(&text));
            }
            for at in 0..=word.len() {
                for byte in 0_u8..=127 {
                    let mut text = word.to_owned();
                    text.insert(at, byte as char);
                    assert_eq!(accepts(&text), expected(&text), "{text:?}");
                }
            }
        }
        for text in ["primarK", "DÁNGER", "ＳＵＣＣＥＳＳ", "\u{200b}primary", "default\u{0}"]
        {
            assert!(!accepts(text), "{text:?}");
        }
    }
}
