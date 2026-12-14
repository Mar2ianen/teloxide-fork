use super::{ComplexTag, Kind, NewLineRepeatedTag, Place, SimpleTag, Tag, TagWriter};

mod pre_fence;
use pre_fence::PRE_CLOSE;

mod custom_emoji_policy;
use custom_emoji_policy::CUSTOM_EMOJI_OPEN;

pub static MARKDOWN: TagWriter = TagWriter {
    bold: SimpleTag::new("*", "*"),
    blockquote: NewLineRepeatedTag::new("**>", ">", ""),
    expandable_blockquote: NewLineRepeatedTag::new("**>", ">", "||"),
    italic: SimpleTag::new("_\r", "_\r"),
    underline: SimpleTag::new("__\r", "__\r"),
    strikethrough: SimpleTag::new("~", "~"),
    spoiler: SimpleTag::new("||", "||"),
    code: SimpleTag::new("`", "`"),
    pre_no_lang: SimpleTag::new("```\n", PRE_CLOSE),
    pre: ComplexTag::new("```", "\n", PRE_CLOSE),
    text_link: ComplexTag::new("[", "](", ")"),
    text_mention: ComplexTag::new("[", "](tg://user?id=", ")"),
    custom_emoji: ComplexTag::new(CUSTOM_EMOJI_OPEN, "](tg://emoji?id=", ")"),
    write_tag_fn: write_tag,
    write_char_fn: crate::markdown::write_escaped_text_char,
    write_code_char_fn: crate::markdown::write_escaped_code_char,
    escape_text_fn: crate::markdown::escape,
};

fn write_tag(tag: &Tag, buf: &mut String) {
    match tag.kind {
        Kind::Bold => buf.push_str(MARKDOWN.bold.get_tag(tag.place)),
        Kind::Blockquote => match tag.place {
            Place::Start => buf.push_str(MARKDOWN.blockquote.start),
            Place::MidNewLine => buf.push_str(MARKDOWN.blockquote.repeat),
            Place::End => buf.push_str(MARKDOWN.blockquote.end),
        },
        Kind::ExpandableBlockquote => match tag.place {
            Place::Start => buf.push_str(MARKDOWN.expandable_blockquote.start),
            Place::MidNewLine => buf.push_str(MARKDOWN.expandable_blockquote.repeat),
            Place::End => buf.push_str(MARKDOWN.expandable_blockquote.end),
        },
        Kind::Italic => buf.push_str(MARKDOWN.italic.get_tag(tag.place)),
        Kind::Underline => buf.push_str(MARKDOWN.underline.get_tag(tag.place)),
        Kind::Strikethrough => buf.push_str(MARKDOWN.strikethrough.get_tag(tag.place)),
        Kind::Spoiler => buf.push_str(MARKDOWN.spoiler.get_tag(tag.place)),
        Kind::Code => buf.push_str(MARKDOWN.code.get_tag(tag.place)),
        Kind::Pre(lang) => match tag.place {
            Place::Start => match lang {
                Some(lang) => {
                    buf.push_str(MARKDOWN.pre.start);
                    write_pre_language(lang, buf);
                    buf.push_str(MARKDOWN.pre.middle);
                }
                None => buf.push_str(MARKDOWN.pre_no_lang.start),
            },
            Place::MidNewLine => unreachable!(),
            Place::End => buf.push_str(lang.map_or(MARKDOWN.pre_no_lang.end, |_| MARKDOWN.pre.end)),
        },
        Kind::TextLink(url) => match tag.place {
            Place::Start => buf.push_str(MARKDOWN.text_link.start),
            Place::MidNewLine => unreachable!(),
            Place::End => {
                buf.push_str(MARKDOWN.text_link.middle);
                write_link_destination(url, buf);
                buf.push_str(MARKDOWN.text_link.end);
            }
        },
        Kind::TextMention(id) => match tag.place {
            Place::Start => buf.push_str(MARKDOWN.text_mention.start),
            Place::MidNewLine => unreachable!(),
            Place::End => {
                buf.push_str(MARKDOWN.text_mention.middle);
                buf.push_str(&id.to_string());
                buf.push_str(MARKDOWN.text_mention.end);
            }
        },
        Kind::CustomEmoji(custom_emoji_id) => match tag.place {
            Place::Start => buf.push_str(MARKDOWN.custom_emoji.start),
            Place::MidNewLine => unreachable!(),
            Place::End => {
                buf.push_str(MARKDOWN.custom_emoji.middle);
                write_tg_query_destination(&custom_emoji_id.0, buf);
                buf.push_str(MARKDOWN.custom_emoji.end);
            }
        },
        Kind::DateTime { unix_time, date_time_format } => match tag.place {
            Place::Start => buf.push_str("!["),
            Place::MidNewLine => unreachable!(),
            Place::End => {
                use std::fmt::Write as _;
                buf.push_str("](tg://time?unix=");
                let _ = write!(buf, "{unix_time}");
                if let Some(format) = date_time_format {
                    buf.push_str("&format=");
                    write_tg_query_destination(format, buf);
                }
                buf.push(')');
            }
        },
    }
}

/// Escapes a value placed inside a `tg://` query destination
/// (`tg://emoji?id=...`, `tg://time?...&format=...`): Markdown
/// destination escapes for `\` and `)`, plus percent-encoding of the
/// URI query delimiters `&` and `#` (and `%` itself, for injectivity)
/// so a hostile id/format cannot forge
/// extra query parameters (duplicate `unix=`) or a fragment and cannot
/// close the destination early (audit B8-D34). Ordinary link URLs keep
/// using [`write_link_destination`] so legitimate `&` query separators
/// in http(s) links are preserved.
fn write_tg_query_destination(value: &str, buf: &mut String) {
    for ch in value.chars() {
        match ch {
            '\\' | ')' => {
                buf.push('\\');
                buf.push(ch);
            }
            '&' => buf.push_str("%26"),
            '#' => buf.push_str("%23"),
            // Hunt R04: encode `%` itself so the encoding is injective
            // (a literal `%26` in the value cannot collide with an
            // encoded `&`).
            '%' => buf.push_str("%25"),
            ch => buf.push(ch),
        }
    }
}

fn write_link_destination(value: &str, buf: &mut String) {
    for ch in value.chars() {
        if matches!(ch, '\\' | ')') {
            buf.push('\\');
        }
        buf.push(ch);
    }
}

fn write_pre_language(language: &str, buf: &mut String) {
    for ch in language.chars() {
        if matches!(ch, '\r' | '\n') {
            continue;
        }
        if matches!(ch, '`' | '\\') {
            buf.push('\\');
        }
        buf.push(ch);
    }
}

#[cfg(test)]
mod tests {
    use super::{write_link_destination, write_tag};
    use crate::render::{Kind, Tag};

    #[test]
    fn link_destinations_are_escaped() {
        let mut output = String::new();
        write_link_destination(r"a)\b", &mut output);
        assert_eq!(output, r"a\)\\b");
    }

    #[test]
    fn custom_emoji_id_cannot_close_destination_early() {
        // Audit B8-D34: a hostile emoji id must not terminate the
        // tg://emoji destination early and forge a second link.
        let id = teloxide_core::types::CustomEmojiId("1) https://evil.example/ (".to_string());
        let mut output = String::new();
        write_tag(&Tag::end(Kind::CustomEmoji(&id), 0, 0), &mut output);
        assert_eq!(output, r"](tg://emoji?id=1\) https://evil.example/ ()");
    }

    #[test]
    fn datetime_format_cannot_forge_unix_param() {
        // Audit B8-D34: `&` inside the format must not split the query
        // and forge a duplicate unix= parameter.
        let mut output = String::new();
        write_tag(
            &Tag::end(
                Kind::DateTime { unix_time: 123, date_time_format: Some("x&unix=999") },
                0,
                0,
            ),
            &mut output,
        );
        assert_eq!(output, "](tg://time?unix=123&format=x%26unix=999)");

        // Hunt R04: encoding is injective — a literal `%26` in the
        // format must not collide with an encoded `&`.
        let mut output = String::new();
        write_tag(
            &Tag::end(Kind::DateTime { unix_time: 123, date_time_format: Some("a%26b&c") }, 0, 0),
            &mut output,
        );
        assert_eq!(output, "](tg://time?unix=123&format=a%2526b%26c)");
    }

    #[test]
    fn pre_languages_are_escaped() {
        for (language, expected) in [
            ("rust", "```rust\n"),
            ("ru`st", "```ru\\`st\n"),
            (r"ru\st", "```ru\\\\st\n"),
            ("ru\nst\r", "```rust\n"),
        ] {
            let mut output = String::new();
            write_tag(&Tag::start(Kind::Pre(Some(language)), 0, 0), &mut output);
            assert_eq!(output, expected);
        }
    }
}
