use super::{ComplexTag, Kind, NewLineRepeatedTag, Place, SimpleTag, Tag, TagWriter};

mod pre_fence;
use pre_fence::PRE_CLOSE;

mod custom_emoji_policy;
use custom_emoji_policy::CUSTOM_EMOJI_OPEN;

pub static MARKDOWN: TagWriter = TagWriter {
    bold: SimpleTag::new("*", "*"),
    blockquote: NewLineRepeatedTag::new("**>", ">", ""),
    expandable_blockquote: NewLineRepeatedTag::new("**>", ">", "||"),
    italic: SimpleTag::new("_", "_"),
    underline: SimpleTag::new("__", "__"),
    strikethrough: SimpleTag::new("~", "~"),
    spoiler: SimpleTag::new("||", "||"),
    code: SimpleTag::new("`", "`"),
    pre_no_lang: SimpleTag::new("```\n", PRE_CLOSE),
    pre: ComplexTag::new("```", "\n", PRE_CLOSE),
    text_link: ComplexTag::new("[", "](", ")"),
    text_mention: ComplexTag::new("[", teloxide_url::TG_USER_MENTION_MARKDOWN_SUFFIX, ")"),
    custom_emoji: ComplexTag::new(
        CUSTOM_EMOJI_OPEN,
        teloxide_url::TG_CUSTOM_EMOJI_MARKDOWN_SUFFIX,
        ")",
    ),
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
        Kind::ExpandableBlockquoteEndBeforeLf => {
            buf.push_str(MARKDOWN.expandable_blockquote.end);
        }
        Kind::ExpandableBlockquoteEndAfterLf => (),
        Kind::Italic => write_underscore_tag(MARKDOWN.italic.get_tag(tag.place), buf),
        Kind::Underline => write_underscore_tag(MARKDOWN.underline.get_tag(tag.place), buf),
        Kind::Strikethrough => buf.push_str(MARKDOWN.strikethrough.get_tag(tag.place)),
        Kind::Spoiler => buf.push_str(MARKDOWN.spoiler.get_tag(tag.place)),
        Kind::Code => buf.push_str(MARKDOWN.code.get_tag(tag.place)),
        Kind::Pre(lang) => match tag.place {
            Place::Start => match lang {
                Some(lang) => {
                    buf.push_str(MARKDOWN.pre.start);
                    crate::markdown::write_pre_language(lang, buf);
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
                buf.push_str(&custom_emoji_id.0);
                buf.push_str(MARKDOWN.custom_emoji.end);
            }
        },
        Kind::DateTime { unix_time, date_time_format } => match tag.place {
            Place::Start => buf.push_str("!["),
            Place::MidNewLine => unreachable!(),
            Place::End => {
                use std::fmt::Write as _;
                buf.push_str("](");
                buf.push_str(teloxide_url::TG_TIME_PREFIX);
                let _ = write!(buf, "{unix_time}");
                if let Some(format) = date_time_format {
                    buf.push_str("&format=");
                    buf.push_str(&teloxide_url::escape_query_value(format));
                }
                buf.push(')');
            }
        },
    }
}

fn write_underscore_tag(marker: &str, buf: &mut String) {
    // Literal underscores in Markdown text are escaped. A trailing raw
    // underscore from a formatting marker must not join this marker:
    // TDLib greedily reads "__". An empty link separates the markers
    // without adding visible text or an entity, even inside another span.
    if let Some(prefix) = buf.as_bytes().strip_suffix(b"_") {
        let backslashes = prefix.iter().rev().take_while(|&&byte| byte == b'\\').count();
        if backslashes.is_multiple_of(2) {
            buf.push_str("[]()");
        }
    }
    buf.push_str(marker);
}

fn write_link_destination(value: &str, buf: &mut String) {
    for ch in value.chars() {
        if matches!(ch, '\\' | ')') {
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
    fn datetime_format_uses_the_canonical_query_encoding() {
        let format = "M % d";
        let mut output = String::new();
        write_tag(
            &Tag::end(Kind::DateTime { unix_time: 123, date_time_format: Some(format) }, 0, 0),
            &mut output,
        );
        let url = teloxide_url::time_url(123, format).unwrap();
        assert_eq!(output, format!("]({url})"));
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
