use super::{ComplexTag, Kind, NewLineRepeatedTag, Place, SimpleTag, Tag, TagWriter};

pub static HTML: TagWriter = TagWriter {
    bold: SimpleTag::new("<b>", "</b>"),
    blockquote: NewLineRepeatedTag::new("<blockquote>", "", "</blockquote>"),
    expandable_blockquote: NewLineRepeatedTag::new("<blockquote expandable>", "", "</blockquote>"),
    italic: SimpleTag::new("<i>", "</i>"),
    underline: SimpleTag::new("<u>", "</u>"),
    strikethrough: SimpleTag::new("<s>", "</s>"),
    spoiler: SimpleTag::new("<tg-spoiler>", "</tg-spoiler>"),
    code: SimpleTag::new("<code>", "</code>"),
    pre_no_lang: SimpleTag::new("<pre>", "</pre>"),
    pre: ComplexTag::new("<pre><code class=\"language-", "\">", "</code></pre>"),
    text_link: ComplexTag::new("<a href=\"", "\">", "</a>"),
    text_mention: ComplexTag::new("<a href=\"tg://user?id=", "\">", "</a>"),
    custom_emoji: ComplexTag::new("<tg-emoji emoji-id=\"", "\">", "</tg-emoji>"),
    write_tag_fn: write_tag,
    write_char_fn: crate::html::write_escaped_text_char,
    // HTML text escaping is context-free (&<> everywhere, code included).
    write_code_char_fn: crate::html::write_escaped_text_char,
    escape_text_fn: crate::html::escape,
};

fn write_tag(tag: &Tag, buf: &mut String) {
    match tag.kind {
        Kind::Bold => buf.push_str(HTML.bold.get_tag(tag.place)),
        Kind::Blockquote => match tag.place {
            Place::Start => buf.push_str(HTML.blockquote.start),
            Place::MidNewLine => (), // HTML doesn't need an explicit tag for that
            Place::End => buf.push_str(HTML.blockquote.end),
        },
        Kind::ExpandableBlockquote => match tag.place {
            Place::Start => buf.push_str(HTML.expandable_blockquote.start),
            Place::MidNewLine => (), // HTML doesn't need an explicit tag for that
            Place::End => buf.push_str(HTML.expandable_blockquote.end),
        },
        Kind::Italic => buf.push_str(HTML.italic.get_tag(tag.place)),
        Kind::Underline => buf.push_str(HTML.underline.get_tag(tag.place)),
        Kind::Strikethrough => buf.push_str(HTML.strikethrough.get_tag(tag.place)),
        Kind::Spoiler => buf.push_str(HTML.spoiler.get_tag(tag.place)),
        Kind::Code => buf.push_str(HTML.code.get_tag(tag.place)),
        Kind::Pre(lang) => match tag.place {
            Place::Start => match lang {
                Some(lang) => {
                    buf.push_str(HTML.pre.start);
                    write_attribute(lang, buf);
                    buf.push_str(HTML.pre.middle);
                }
                None => buf.push_str(HTML.pre_no_lang.start),
            },
            Place::MidNewLine => unreachable!(),
            Place::End => buf.push_str(lang.map_or(HTML.pre_no_lang.end, |_| HTML.pre.end)),
        },
        Kind::TextLink(url) => match tag.place {
            Place::Start => {
                buf.push_str(HTML.text_link.start);
                write_attribute(url, buf);
                buf.push_str(HTML.text_link.middle);
            }
            Place::MidNewLine => unreachable!(),
            Place::End => buf.push_str(HTML.text_link.end),
        },
        Kind::TextMention(id) => match tag.place {
            Place::Start => {
                buf.push_str(HTML.text_mention.start);
                buf.push_str(&id.to_string());
                buf.push_str(HTML.text_mention.middle);
            }
            Place::MidNewLine => unreachable!(),
            Place::End => buf.push_str(HTML.text_mention.end),
        },
        Kind::CustomEmoji(custom_emoji_id) => match tag.place {
            Place::Start => {
                buf.push_str(HTML.custom_emoji.start);
                write_attribute(&custom_emoji_id.0, buf);
                buf.push_str(HTML.custom_emoji.middle);
            }
            Place::MidNewLine => unreachable!(),
            Place::End => buf.push_str(HTML.custom_emoji.end),
        },
        Kind::DateTime { unix_time, date_time_format } => match tag.place {
            Place::Start => {
                use std::fmt::Write as _;
                buf.push_str("<tg-time unix=\"");
                let _ = write!(buf, "{unix_time}");
                buf.push('"');
                if let Some(format) = date_time_format {
                    buf.push_str(" format=\"");
                    write_attribute(format, buf);
                    buf.push('"');
                }
                buf.push('>');
            }
            Place::MidNewLine => unreachable!(),
            Place::End => buf.push_str("</tg-time>"),
        },
    }
}

/// Canonical HTML attribute escaping (`&`, `<`, `>`, `"`), shared by the
/// render-IR writer and the standalone `crate::html` helpers (audit
/// B8-D28) so attribute contexts cannot diverge.
pub(crate) fn write_attribute(value: &str, buf: &mut String) {
    for ch in value.chars() {
        match ch {
            '&' => buf.push_str("&amp;"),
            '<' => buf.push_str("&lt;"),
            '>' => buf.push_str("&gt;"),
            '"' => buf.push_str("&quot;"),
            ch => buf.push(ch),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::write_attribute;

    #[test]
    fn attributes_are_escaped() {
        let mut output = String::new();
        write_attribute("a&<b>\"", &mut output);
        assert_eq!(output, "a&amp;&lt;b&gt;&quot;");
    }
}
