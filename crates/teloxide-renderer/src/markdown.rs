//! Utils for working with the [Markdown V2 message style][spec].
//!
//! [spec]: https://core.telegram.org/bots/api#markdownv2-style

use teloxide_core::types::{User, UserId};

mod link_destination_policy;
mod separator_policy;
use link_destination_policy::link_url_escape;
use separator_policy::{italic_needs_separator, underline_needs_separator};

/// Applies the bold font style to the string.
///
/// Passed string will not be automatically escaped because it can contain
/// nested markup.
#[must_use = "This function returns a new string, rather than mutating the argument, so calling it \
              without using its output does nothing useful"]
pub fn bold(s: &str) -> String {
    format!("*{s}*")
}

/// Applies the block quotation style to the string.
/// A trailing LF remains the final byte of the returned fragment.
///
/// Passed string will not be automatically escaped because it can contain
/// nested markup.
#[must_use = "This function returns a new string, rather than mutating the argument, so calling it \
              without using its output does nothing useful"]
pub fn blockquote(s: &str) -> String {
    quote(s, "")
}

/// Applies the expandable block quotation style to the string.
/// A trailing LF remains the final byte of the returned fragment.
///
/// Passed string will not be automatically escaped because it can contain
/// nested markup.
#[must_use = "This function returns a new string, rather than mutating the argument, so calling it \
              without using its output does nothing useful"]
pub fn expandable_blockquote(s: &str) -> String {
    quote(s, "||")
}

fn quote(s: &str, end: &str) -> String {
    // Interior line breaks continue the quote, but an owned terminal LF
    // separates the quote from the caller's next Markdown fragment.
    let (body, terminal_lf) = s.strip_suffix('\n').map_or((s, ""), |body| (body, "\n"));
    format!("**>{}{end}{terminal_lf}", body.replace('\n', "\n>"))
}

/// Applies the italic font style to the string.
///
/// Can be safely used with `utils::markdown::underline()`.
/// Passed string will not be automatically escaped because it can contain
/// nested markup.
#[must_use = "This function returns a new string, rather than mutating the argument, so calling it \
              without using its output does nothing useful"]
pub fn italic(s: &str) -> String {
    // __ is greedy: keep an inner underline opener from taking our first _.
    let separator = if italic_needs_separator(s.as_bytes()) { "**" } else { "" };
    format!("_{separator}{s}_")
}

/// Applies the underline font style to the string.
///
/// Can be safely used with `utils::markdown::italic()`.
/// Passed string will not be automatically escaped because it can contain
/// nested markup.
#[must_use = "This function returns a new string, rather than mutating the argument, so calling it \
              without using its output does nothing useful"]
pub fn underline(s: &str) -> String {
    // The final _ of nested italic must not merge with our __. An escaped
    // literal underscore is already a separate token.
    let separator = if underline_needs_separator(s.as_bytes()) { "**" } else { "" };
    format!("__{s}{separator}__")
}

/// Applies the strikethrough font style to the string.
///
/// Passed string will not be automatically escaped because it can contain
/// nested markup.
#[must_use = "This function returns a new string, rather than mutating the argument, so calling it \
              without using its output does nothing useful"]
pub fn strike(s: &str) -> String {
    format!("~{s}~")
}

/// Builds an inline link with an anchor.
///
/// Escapes closing parentheses, backslashes, and backticks inside the URL.
/// The anchor is already-formatted MarkdownV2 and is inserted unchanged.
/// Use `link(url, &escape(label))` for a plain-text label.
#[must_use = "This function returns a new string, rather than mutating the argument, so calling it \
              without using its output does nothing useful"]
pub fn link(url: &str, text: &str) -> String {
    let capacity = escaped_link_url_len(url)
        .checked_add(text.len())
        .and_then(|len| len.checked_add(4)) // [, ](, )
        .expect("MarkdownV2 link is too long");
    let mut output = String::with_capacity(capacity);
    output.push('[');
    output.push_str(text);
    output.push_str("](");
    append_escaped_link_url(&mut output, url);
    output.push(')');
    output
}

/// Builds an inline user mention link with an anchor.
#[must_use = "This function returns a new string, rather than mutating the argument, so calling it \
              without using its output does nothing useful"]
pub fn user_mention(user_id: UserId, text: &str) -> String {
    // Destination spelling owned by the teloxide-url leaf (#215).
    link(format!("{}{user_id}", teloxide_url::TG_USER_MENTION_PREFIX).as_str(), text)
}

/// Formats the code block.
///
/// Escapes ``` and `\` characters inside the block.
#[must_use = "This function returns a new string, rather than mutating the argument, so calling it \
              without using its output does nothing useful"]
pub fn code_block(code: &str) -> String {
    format!("```\n{}\n```", escape_code(code))
}

/// Formats the code block with a specific language syntax.
///
/// Escapes ``` and `\` characters inside the block.
#[must_use = "This function returns a new string, rather than mutating the argument, so calling it \
              without using its output does nothing useful"]
pub fn code_block_with_lang(code: &str, lang: &str) -> String {
    let mut output = String::new();
    output.push_str("```");
    write_pre_language(lang, &mut output);
    output.push('\n');
    for ch in code.chars() {
        write_escaped_code_char(ch, &mut output);
    }
    output.push_str("\n```");
    output
}

pub(crate) fn write_pre_language(language: &str, buf: &mut String) {
    for ch in language.chars().filter(|ch| !matches!(ch, '\r' | '\n')) {
        write_escaped_code_char(ch, buf);
    }
}

/// Formats the string as an inline code.
///
/// Escapes ``` and `\` characters inside the block.
#[must_use = "This function returns a new string, rather than mutating the argument, so calling it \
              without using its output does nothing useful"]
pub fn code_inline(s: &str) -> String {
    format!("`{}`", escape_code(s))
}

/// Escapes the string to be shown "as is" within the Telegram [Markdown
/// v2][spec] message style.
///
/// [spec]: https://core.telegram.org/bots/api#markdownv2-style
#[must_use = "This function returns a new string, rather than mutating the argument, so calling it \
              without using its output does nothing useful"]
pub fn escape(s: &str) -> String {
    let mut output = String::with_capacity(s.len());
    for c in s.chars() {
        write_escaped_text_char(c, &mut output);
    }
    output
}

#[inline]
pub(super) fn write_escaped_text_char(ch: char, buf: &mut String) {
    if super::render::literal_policy::markdown_reserved(u32::from(ch)) {
        buf.push('\\');
    }
    buf.push(ch);
}

/// Char writer for code/pre spans (audit B8-D32): Telegram MarkdownV2
/// escapes only `` ` `` and `\` inside code, everything else verbatim.
#[inline]
pub(super) fn write_escaped_code_char(ch: char, buf: &mut String) {
    if matches!(ch, '`' | '\\') {
        buf.push('\\');
    }
    buf.push(ch);
}

/// Escapes closing parentheses and backslashes in a MarkdownV2 link
/// destination. Backticks are also escaped to preserve the existing output
/// convention.
#[must_use = "This function returns a new string, rather than mutating the argument, so calling it \
              without using its output does nothing useful"]
pub fn escape_link_url(s: &str) -> String {
    let mut output = String::with_capacity(escaped_link_url_len(s));
    append_escaped_link_url(&mut output, s);
    output
}

fn escaped_link_url_len(url: &str) -> usize {
    let extra = url.bytes().filter(|&byte| link_url_escape(byte)).count();
    url.len().checked_add(extra).expect("escaped MarkdownV2 URL is too long")
}

fn append_escaped_link_url(output: &mut String, url: &str) {
    let mut start = 0;
    for (index, byte) in url.bytes().enumerate() {
        if link_url_escape(byte) {
            // Escapable bytes are ASCII, so these indices are UTF-8 boundaries.
            output.push_str(&url[start..index]);
            output.push('\\');
            start = index;
        }
    }
    output.push_str(&url[start..]);
}

/// Escapes all markdown special characters specific for the code block (``` and
/// `\`).
#[must_use = "This function returns a new string, rather than mutating the argument, so calling it \
              without using its output does nothing useful"]
pub fn escape_code(s: &str) -> String {
    let mut output = String::with_capacity(s.len());
    for c in s.chars() {
        write_escaped_code_char(c, &mut output);
    }
    output
}

#[must_use = "This function returns a new string, rather than mutating the argument, so calling it \
              without using its output does nothing useful"]
pub fn user_mention_or_link(user: &User) -> String {
    match user.mention() {
        Some(mention) => escape(&mention),
        None => link(user.url().as_str(), &escape(&user.full_name())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bold() {
        assert_eq!(bold(" foobar "), "* foobar *");
        assert_eq!(bold(" _foobar_ "), "* _foobar_ *");
        assert_eq!(bold("~(`foobar`)~"), "*~(`foobar`)~*");
    }

    #[test]
    fn test_italic() {
        assert_eq!(italic(" foobar "), "_ foobar _");
        assert_eq!(italic("*foobar*"), "_*foobar*_");
        assert_eq!(italic("~(foobar)~"), "_~(foobar)~_");
    }

    #[test]
    fn test_underline() {
        assert_eq!(underline(" foobar "), "__ foobar __");
        assert_eq!(underline("*foobar*"), "__*foobar*__");
        assert_eq!(underline("~(foobar)~"), "__~(foobar)~__");
    }

    #[test]
    fn test_strike() {
        assert_eq!(strike(" foobar "), "~ foobar ~");
        assert_eq!(strike("*foobar*"), "~*foobar*~");
        assert_eq!(strike("*(foobar)*"), "~*(foobar)*~");
    }

    #[test]
    fn test_italic_with_underline() {
        assert_eq!(underline(italic("foobar").as_str()), "___foobar_**__");
        assert_eq!(italic(underline("foobar").as_str()), "_**__foobar___");
    }

    #[test]
    fn test_link() {
        assert_eq!(
            link("https://www.google.com/(`foobar`)", "google"),
            r"[google](https://www.google.com/(\`foobar\`\))",
        );
    }

    #[test]
    fn test_user_mention() {
        assert_eq!(
            user_mention(UserId(123_456_789), "pwner666"),
            "[pwner666](tg://user?id=123456789)"
        );
    }

    #[test]
    fn test_blockquote() {
        assert_eq!(blockquote("foobar\n\nfoo\nbar"), "**>foobar\n>\n>foo\n>bar");
    }

    #[test]
    fn quote_helpers_keep_the_terminal_lf_after_the_quote_token() {
        assert_eq!(blockquote(""), "**>");
        assert_eq!(expandable_blockquote(""), "**>||");
        assert_eq!(blockquote("\n"), "**>\n");
        assert_eq!(expandable_blockquote("\n"), "**>||\n");
        assert_eq!(blockquote("text\n\n"), "**>text\n>\n");
        assert_eq!(expandable_blockquote("text\n\n"), "**>text\n>||\n");
    }

    #[test]
    fn test_expandable_blockquote() {
        assert_eq!(expandable_blockquote("foobar\n\nfoo\nbar"), "**>foobar\n>\n>foo\n>bar||");
    }

    #[test]
    fn test_code_block() {
        assert_eq!(
            code_block("pre-'formatted'\nfixed-width \\code `block`"),
            "```\npre-'formatted'\nfixed-width \\\\code \\`block\\`\n```"
        );
    }

    #[test]
    fn test_code_block_with_lang() {
        assert_eq!(
            code_block_with_lang("pre-'formatted'\nfixed-width \\code `block`", "[python]"),
            "```[python]\npre-'formatted'\nfixed-width \\\\code \\`block\\`\n```"
        );
        assert_eq!(code_block_with_lang("x", "c++"), "```c++\nx\n```");
        assert_eq!(code_block_with_lang("x", "ru\nst\r"), "```rust\nx\n```");
    }

    #[test]
    fn test_code_inline() {
        assert_eq!(code_inline(" let x = (1, 2, 3); "), "` let x = (1, 2, 3); `");
        assert_eq!(code_inline("<html>foo</html>"), "`<html>foo</html>`");
        assert_eq!(code_inline(r" `(code inside code \ )` "), r"` \`(code inside code \\ )\` `");
    }

    #[test]
    fn test_escape() {
        assert_eq!(escape("\\!"), r"\\\!");
        assert_eq!(escape("* foobar *"), r"\* foobar \*");
        assert_eq!(
            escape(r"_ * [ ] ( ) ~ \ ` > # + - = | { } . !"),
            r"\_ \* \[ \] \( \) \~ \\ \` \> \# \+ \- \= \| \{ \} \. \!",
        );
    }

    #[test]
    fn link_and_url_helper_preserve_the_same_destination_bytes() {
        for (url, escaped) in [
            ("", ""),
            ("https://example.com/plain", "https://example.com/plain"),
            ("https://example.com/🪐/ёж", "https://example.com/🪐/ёж"),
            (r"🪐)\`é\)", r"🪐\)\\\`é\\\)"),
            (r"\)", r"\\\)"),
        ] {
            assert_eq!(escape_link_url(url), escaped, "{url:?}");
            assert_eq!(link(url, "🦀*label*"), format!("[🦀*label*]({escaped})"), "{url:?}");
        }
    }

    #[test]
    fn test_escape_link_url() {
        assert_eq!(
            escape_link_url(r"https://en.wikipedia.org/wiki/Development+(Software)"),
            r"https://en.wikipedia.org/wiki/Development+(Software\)"
        );
        assert_eq!(
            escape_link_url(r"https://en.wikipedia.org/wiki/`"),
            r"https://en.wikipedia.org/wiki/\`"
        );
        assert_eq!(escape_link_url(r"_*[]()~`#+-=|{}.!\"), r"_*[](\)~\`#+-=|{}.!\\");
    }

    #[test]
    fn inline_link_keeps_visible_markup_and_escapes_the_destination() {
        assert_eq!(
            link(r"https://example.com/a\b)", "*label*"),
            r"[*label*](https://example.com/a\\b\))",
        );
        assert_eq!(
            link("https://example.com?q=1", "*label*"),
            "[*label*](https://example.com?q=1)"
        );
    }

    #[test]
    fn encoded_link_destination_round_trips() {
        // Model the documented destination grammar independently of the encoder.
        fn decode(s: &str) -> Option<String> {
            let mut chars = s.chars();
            let mut output = String::new();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => output.push(chars.next().filter(|c| matches!(c, '\x01'..='\x7e'))?),
                    ')' => return None,
                    _ => output.push(c),
                }
            }
            Some(output)
        }

        let alphabet = ('\x01'..='\x7e').chain(['é', '🦀']);
        assert_eq!(decode(&escape_link_url("")).as_deref(), Some(""));
        for a in alphabet.clone() {
            for b in alphabet.clone() {
                let plain = String::from_iter([a, b]);
                assert_eq!(
                    decode(&escape_link_url(&plain)).as_deref(),
                    Some(plain.as_str()),
                    "input {plain:?}",
                );
            }
        }
    }

    #[test]
    fn test_escape_code() {
        assert_eq!(escape_code(r"` \code inside the code\ `"), r"\` \\code inside the code\\ \`");
        assert_eq!(escape_code(r"_*[]()~`#+-=|{}.!\"), r"_*[]()~\`#+-=|{}.!\\");
    }

    #[test]
    fn user_mention_link() {
        let user_with_username = User {
            id: UserId(0),
            is_bot: false,
            first_name: "".to_string(),
            last_name: None,
            username: Some("abcd".to_string()),
            language_code: None,
            is_premium: false,
            added_to_attachment_menu: false,
        };
        assert_eq!(user_mention_or_link(&user_with_username), "@abcd");
        // Telegram allows underscores in usernames
        // https://telegram.org/faq?setln=en#q-what-can-i-use-as-my-username
        let user_with_username_underscore =
            User { username: Some("Abcd_Efg".to_string()), ..user_with_username };
        assert_eq!(user_mention_or_link(&user_with_username_underscore), "@Abcd\\_Efg");
        let user_without_username = User {
            id: UserId(123_456_789),
            is_bot: false,
            first_name: "Name".to_string(),
            last_name: None,
            username: None,
            language_code: None,
            is_premium: false,
            added_to_attachment_menu: false,
        };
        assert_eq!(user_mention_or_link(&user_without_username), "[Name](tg://user/?id=123456789)")
    }
}
