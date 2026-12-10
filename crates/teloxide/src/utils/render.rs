//! Utils for rendering HTML and Markdown output.

use teloxide_core::types::{MessageEntity, MessageEntityKind as MEK};

use tag::*;

pub use helper::RenderMessageTextHelper;

mod helper;
mod html;
pub(super) mod literal_policy;
mod markdown;
mod tag;
mod tag_order;

/// Parses text and message entities to produce the final formatted output.
///
/// Equality is structural: it compares the text, ordered rendering tags
/// (boundary, UTF-16 offset, entity index, kind and payload), and the ordered
/// sequence of passthrough entity kinds and their payloads. Passthrough
/// offsets and lengths are not stored. A rendered text mention stores the
/// user's ID, not their profile. Equality does not compare the output of
/// `as_html` or `as_markdown`.
#[derive(Clone, Eq, PartialEq)]
pub struct Renderer<'a> {
    text: &'a str,
    tags: Vec<Tag<'a>>,
    passthrough_entities: Vec<&'a MEK>,
}

impl<'a> Renderer<'a> {
    /// Creates a new [`Renderer`] instance with given text and message
    /// entities.
    ///
    /// # Arguments
    ///
    /// - `text`: The input text to be parsed.
    /// - `entities`: The message entities (formatting, links, etc.) to be
    ///   applied to the text.
    #[must_use]
    pub fn new(text: &'a str, entities: &'a [MessageEntity]) -> Self {
        // get the needed size for the new tags that we want to parse from entities
        let needed_size: usize = entities
            .iter()
            .filter(|e| {
                matches!(
                    e.kind,
                    MEK::Bold
                        | MEK::Blockquote
                        | MEK::ExpandableBlockquote
                        | MEK::Italic
                        | MEK::Underline
                        | MEK::Strikethrough
                        | MEK::Spoiler
                        | MEK::Code
                        | MEK::Pre { .. }
                        | MEK::TextLink { .. }
                        | MEK::TextMention { .. }
                        | MEK::CustomEmoji { .. }
                        | MEK::DateTime { unix_time: Some(_), .. }
                )
            })
            .count()
            * 2; // 2 because we insert two tags for each entity

        let mut tags = Vec::with_capacity(needed_size);
        let mut passthrough_entities = Vec::new();

        // Newline boundaries (UTF-16 offset just past each `\n`) are
        // computed in one pass, only when a blockquote needs them, and
        // sliced per quote by binary search — rescanning the text prefix
        // for every quote is quadratic for quotes near the end (#166).
        let newline_offsets: Option<Vec<usize>> = entities
            .iter()
            .any(|entity| matches!(entity.kind, MEK::Blockquote | MEK::ExpandableBlockquote))
            .then(|| {
                text.encode_utf16()
                    .enumerate()
                    .filter_map(|(offset, unit)| (unit == u16::from(b'\n')).then_some(offset + 1))
                    .collect()
            });

        for (index, entity) in entities.iter().enumerate() {
            let kind = match &entity.kind {
                MEK::Bold => Kind::Bold,
                MEK::Blockquote => Kind::Blockquote,
                MEK::ExpandableBlockquote => Kind::ExpandableBlockquote,
                MEK::Italic => Kind::Italic,
                MEK::Underline => Kind::Underline,
                MEK::Strikethrough => Kind::Strikethrough,
                MEK::Spoiler => Kind::Spoiler,
                MEK::Code => Kind::Code,
                MEK::Pre { language } => Kind::Pre(language.as_ref().map(String::as_str)),
                MEK::TextLink { url } => Kind::TextLink(url.as_str()),
                MEK::TextMention { user } => Kind::TextMention(user.id.0),
                MEK::CustomEmoji { custom_emoji_id } => Kind::CustomEmoji(custom_emoji_id),
                MEK::DateTime { unix_time: Some(unix_time), date_time_format } => Kind::DateTime {
                    unix_time: *unix_time,
                    date_time_format: date_time_format.as_deref(),
                },
                _ => {
                    passthrough_entities.push(&entity.kind);
                    continue;
                }
            };

            // FIXME: maybe instead of clone store all the `kind`s in a seperate
            // vector and then just store the index here?
            tags.push(Tag::start(kind.clone(), entity.offset, index));

            if matches!(kind, Kind::Blockquote | Kind::ExpandableBlockquote) {
                let newlines = newline_offsets.as_deref().unwrap_or(&[]);
                let range_end = entity.offset.saturating_add(entity.length);
                let start = newlines.partition_point(|&off| off <= entity.offset);
                let end = newlines.partition_point(|&off| off <= range_end);
                for new_line_offset in &newlines[start..end] {
                    tags.push(Tag::mid_new_line(kind.clone(), *new_line_offset, index));
                }
            }

            tags.push(Tag::end(kind, entity.offset + entity.length, index));
        }

        tags.sort_unstable_by(|left, right| left.cmp_position(right, entities));

        Self { text, tags, passthrough_entities }
    }

    /// Returns entities whose semantic kind is preserved only as visible text.
    ///
    /// Telegram doesn't provide explicit HTML or MarkdownV2 markup for these
    /// entity kinds. The renderer keeps their text, while callers can inspect
    /// this iterator when a lossless semantic round-trip is required.
    pub fn passthrough_entities(&self) -> impl ExactSizeIterator<Item = &'a MEK> + '_ {
        self.passthrough_entities.iter().copied()
    }

    /// Returns `true` when at least one entity couldn't be represented as
    /// markup.
    #[must_use]
    pub fn has_passthrough_entities(&self) -> bool {
        !self.passthrough_entities.is_empty()
    }

    /// Renders text with a given [`TagWriter`].
    ///
    /// This method iterates through the text and the associated position tags
    /// and writes the text with the appropriate tags to a buffer, which is then
    /// returned as a `String`.
    ///
    /// If there are no tags, escape the text without computing UTF-16 offsets.
    #[must_use]
    fn format(&self, writer: &TagWriter) -> String {
        if self.tags.is_empty() {
            return (writer.escape_text_fn)(self.text);
        }

        let mut buffer =
            String::with_capacity(self.text.len() + writer.get_extra_size_for_tags(&self.tags));
        let mut tags = self.tags.iter();
        let mut current_tag = tags.next();

        let mut prev_point = None;

        for (idx, point) in self.text.encode_utf16().enumerate() {
            loop {
                match current_tag {
                    Some(tag) if tag.offset == idx => {
                        (writer.write_tag_fn)(tag, &mut buffer);
                        current_tag = tags.next();
                    }
                    _ => break,
                }
            }

            let ch = if let Some(previous) = prev_point.take() {
                // `text` is a valid `&str`, so its UTF-16 stream never holds
                // lone surrogates and this pair always decodes. Fall back to
                // the replacement character instead of panicking if that
                // invariant ever breaks.
                char::decode_utf16([previous, point]).next().unwrap().unwrap_or('\u{FFFD}')
            } else {
                match char::decode_utf16([point]).next().unwrap() {
                    Ok(c) => c,
                    Err(unpaired) => {
                        prev_point = Some(unpaired.unpaired_surrogate());
                        continue;
                    }
                }
            };

            (writer.write_char_fn)(ch, &mut buffer);
        }

        for tag in current_tag.into_iter().chain(tags) {
            (writer.write_tag_fn)(tag, &mut buffer);
        }

        buffer
    }

    /// Renders and returns the text as an **HTML-formatted** string.
    #[must_use]
    #[inline]
    pub fn as_html(&self) -> String {
        self.format(&html::HTML)
    }

    /// Renders and returns the text as a **MarkdownV2-formatted** string.
    #[must_use]
    #[inline]
    pub fn as_markdown(&self) -> String {
        self.format(&markdown::MARKDOWN)
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn plain_and_tagged_literal_body_match_for_all_unicode_scalars() {
        let text: String = (0..=0x10ffff).filter_map(char::from_u32).collect();
        let entity =
            [MessageEntity { kind: MEK::Bold, offset: 0, length: text.encode_utf16().count() }];
        let plain = Renderer::new(&text, &[]);
        let tagged = Renderer::new(&text, &entity);
        let html = tagged.as_html();
        let markdown = tagged.as_markdown();
        assert!(
            html.strip_prefix("<b>").and_then(|s| s.strip_suffix("</b>"))
                == Some(plain.as_html().as_str())
        );
        assert!(
            markdown.strip_prefix('*').and_then(|s| s.strip_suffix('*'))
                == Some(plain.as_markdown().as_str())
        );
    }

    #[test]
    fn test_render_simple() {
        let text = "Bold italic <underline_";
        let entities = vec![
            MessageEntity { kind: MEK::Bold, offset: 0, length: 4 },
            MessageEntity { kind: MEK::Italic, offset: 5, length: 6 },
            MessageEntity { kind: MEK::Underline, offset: 12, length: 10 },
        ];

        let render = Renderer::new(text, &entities);

        assert_eq!(render.as_html(), "<b>Bold</b> <i>italic</i> <u>&lt;underline</u>_");
        assert_eq!(render.as_markdown(), "*Bold* _\ritalic_\r __\r<underline__\r\\_");
    }

    #[test]
    fn test_render_pre_with_lang() {
        let text = "Some pre, normal and rusty code";
        let entities = vec![
            MessageEntity { kind: MEK::Pre { language: None }, offset: 5, length: 3 },
            MessageEntity { kind: MEK::Code, offset: 10, length: 6 },
            MessageEntity {
                kind: MEK::Pre { language: Some("rust".to_owned()) },
                offset: 21,
                length: 5,
            },
        ];

        let render = Renderer::new(text, &entities);

        assert_eq!(
            render.as_html(),
            "Some <pre>pre</pre>, <code>normal</code> and <pre><code \
             class=\"language-rust\">rusty</code></pre> code",
        );
        assert_eq!(render.as_markdown(), "Some ```\npre```, `normal` and ```rust\nrusty``` code",);
    }

    #[test]
    fn test_render_date_time() {
        let text = "tomorrow";
        let entities = vec![MessageEntity {
            kind: MEK::DateTime {
                unix_time: Some(1_647_531_900),
                date_time_format: Some("wDT".to_owned()),
            },
            offset: 0,
            length: 8,
        }];

        let render = Renderer::new(text, &entities);

        assert_eq!(
            render.as_html(),
            "<tg-time unix=\"1647531900\" format=\"wDT\">tomorrow</tg-time>"
        );
        assert_eq!(render.as_markdown(), "![tomorrow](tg://time?unix=1647531900&format=wDT)");
    }

    #[test]
    fn test_render_nested() {
        let text = "Some bold both italics";
        let entities = vec![
            MessageEntity { kind: MEK::Bold, offset: 5, length: 9 },
            MessageEntity { kind: MEK::Italic, offset: 10, length: 12 },
        ];

        let render = Renderer::new(text, &entities);

        assert_eq!(render.as_html(), "Some <b>bold <i>both</b> italics</i>");
        assert_eq!(render.as_markdown(), "Some *bold _\rboth* italics_\r");
    }

    #[test]
    fn test_render_complex() {
        let text = "Hi how are you?\nnested entities are cool\nIm in a Blockquote!\nIm in a \
                    multiline Blockquote!\n\nIm in a multiline Blockquote!\nIm in an expandable \
                    Blockquote!\nIm in an expandable multiline Blockquote!\n\nIm in an expandable \
                    multiline Blockquote!";
        let entities = vec![
            MessageEntity { kind: MEK::Bold, offset: 0, length: 2 },
            MessageEntity { kind: MEK::Italic, offset: 3, length: 3 },
            MessageEntity { kind: MEK::Underline, offset: 7, length: 3 },
            MessageEntity { kind: MEK::Strikethrough, offset: 11, length: 3 },
            MessageEntity { kind: MEK::Bold, offset: 16, length: 1 },
            MessageEntity { kind: MEK::Bold, offset: 17, length: 5 },
            MessageEntity { kind: MEK::Underline, offset: 17, length: 4 },
            MessageEntity { kind: MEK::Strikethrough, offset: 17, length: 4 },
            MessageEntity {
                kind: MEK::TextLink { url: url::Url::parse("https://t.me/").unwrap() },
                offset: 23,
                length: 8,
            },
            MessageEntity {
                kind: MEK::TextLink { url: url::Url::parse("tg://user?id=1234567").unwrap() },
                offset: 32,
                length: 3,
            },
            MessageEntity { kind: MEK::Code, offset: 36, length: 4 },
            MessageEntity { kind: MEK::Blockquote, offset: 41, length: 19 },
            MessageEntity { kind: MEK::Blockquote, offset: 61, length: 60 },
            MessageEntity { kind: MEK::ExpandableBlockquote, offset: 122, length: 31 },
            MessageEntity { kind: MEK::ExpandableBlockquote, offset: 154, length: 84 },
        ];

        let render = Renderer::new(text, &entities);

        assert_eq!(
            render.as_html(),
            "<b>Hi</b> <i>how</i> <u>are</u> <s>you</s>?\n<b>n</b><b><u><s>este</s></u>d</b> \
            <a href=\"https://t.me/\">entities</a> <a href=\"tg://user?id=1234567\">are</a> <code>cool</code>\n\
            <blockquote>Im in a Blockquote!</blockquote>\n\
            <blockquote>Im in a multiline Blockquote!\n\nIm in a multiline Blockquote!</blockquote>\n\
            <blockquote expandable>Im in an expandable Blockquote!</blockquote>\n\
            <blockquote expandable>Im in an expandable multiline Blockquote!\n\nIm in an expandable multiline Blockquote!</blockquote>"
        );
        assert_eq!(
            render.as_markdown(),
            "*Hi* _\rhow_\r __\rare__\r ~you~?\n*n**__\r~este~__\rd* [entities](https://t.me/) \
             [are](tg://user?id=1234567) `cool`\n**>Im in a Blockquote\\!\n**>Im in a multiline \
             Blockquote\\!\n>\n>Im in a multiline Blockquote\\!\n**>Im in an expandable \
             Blockquote\\!||\n**>Im in an expandable multiline Blockquote\\!\n>\n>Im in an \
             expandable multiline Blockquote\\!||"
        );
    }

    #[test]
    fn blockquote_newline_offsets_use_utf16_units() {
        let text = "😀a\nb";
        let entities = vec![MessageEntity { kind: MEK::Blockquote, offset: 0, length: 5 }];
        let render = Renderer::new(text, &entities);

        assert_eq!(render.as_html(), "<blockquote>😀a\nb</blockquote>");
        assert_eq!(render.as_markdown(), "**>😀a\n>b");
    }

    #[test]
    fn blockquote_newlines_found_for_unsorted_and_adjacent_quotes() {
        // Entities may arrive unsorted; newline boundaries are sliced
        // per quote range, so order in the slice does not matter.
        let text = "😀a\nb\nc";
        let entities = vec![
            MessageEntity { kind: MEK::Blockquote, offset: 4, length: 3 },
            MessageEntity { kind: MEK::Blockquote, offset: 0, length: 4 },
        ];
        let render = Renderer::new(text, &entities);
        // Adjacent ranges (the second starts where the first ends in
        // UTF-16 units) keep the renderer's existing tag-order
        // behavior; the scan change only affects how newline offsets
        // are located, not ordering.
        assert_eq!(render.as_html(), "<blockquote>😀a\n</blockquote><blockquote>b\nc</blockquote>");
    }

    #[test]
    fn passthrough_entities_are_reported() {
        let text = "@name #tag https://example.com";
        let entities = vec![
            MessageEntity { kind: MEK::Mention, offset: 0, length: 5 },
            MessageEntity { kind: MEK::Hashtag, offset: 6, length: 4 },
            MessageEntity { kind: MEK::Url, offset: 11, length: 19 },
        ];
        let render = Renderer::new(text, &entities);

        assert!(render.has_passthrough_entities());
        assert_eq!(render.passthrough_entities().count(), 3);
        assert_eq!(render.as_html(), text);
        assert_eq!(render.as_markdown(), r"@name \#tag https://example\.com");
    }

    #[test]
    fn surrogate_pair_text_renders_without_panicking() {
        // 😀 is a surrogate pair in UTF-16; bold covers only the emoji.
        let text = "😀a";
        let entities = vec![MessageEntity { kind: MEK::Bold, offset: 0, length: 2 }];
        let render = Renderer::new(text, &entities);

        assert_eq!(render.as_html(), "<b>😀</b>a");
    }

    #[test]
    fn renderer_escapes_dynamic_attribute_and_link_values() {
        let text = "link time code";
        let entities = vec![
            MessageEntity {
                kind: MEK::TextLink {
                    url: url::Url::parse("https://example.com/a)?x=1&y=2").unwrap(),
                },
                offset: 0,
                length: 4,
            },
            MessageEntity {
                kind: MEK::DateTime {
                    unix_time: Some(1),
                    date_time_format: Some("x&\")\\".to_owned()),
                },
                offset: 5,
                length: 4,
            },
            MessageEntity {
                kind: MEK::Pre { language: Some("ru&\"".to_owned()) },
                offset: 10,
                length: 4,
            },
        ];
        let render = Renderer::new(text, &entities);

        assert_eq!(
            render.as_html(),
            "<a href=\"https://example.com/a)?x=1&amp;y=2\">link</a> <tg-time unix=\"1\" \
             format=\"x&amp;&quot;)\\\">time</tg-time> <pre><code \
             class=\"language-ru&amp;&quot;\">code</code></pre>"
        );
        assert_eq!(
            render.as_markdown(),
            "[link](https://example.com/a\\)?x=1&y=2) \
             ![time](tg://time?unix=1&format=x&\"\\)\\\\) ```ru&\"\ncode```"
        );
    }

    #[test]
    fn blockquote_newline_selection_matches_skip_take_oracle() {
        // Independent oracle: the pre-optimization per-quote selection
        // (skip/take over UTF-16 units). Every bounded range — including
        // zero-length, out-of-bounds offsets/lengths, endpoints exactly
        // on newlines, unsorted and overlapping entity sets, and both
        // quote kinds — must select identical mid-newline offsets.
        fn oracle_offsets(text: &str, offset: usize, length: usize) -> Vec<usize> {
            text.encode_utf16()
                .enumerate()
                .skip(offset)
                .take(length)
                .filter_map(|(o, unit)| (unit == u16::from(b'\n')).then_some(o + 1))
                .collect()
        }

        fn selected(renderer: &Renderer<'_>, index: usize) -> Vec<usize> {
            renderer
                .tags
                .iter()
                .filter(|tag| tag.place == Place::MidNewLine && tag.index == index)
                .map(|tag| tag.offset)
                .collect()
        }

        for text in ["a\nb\n", "😀a\nb", "\n\n", "no newlines", "é\n😀\nx\n", ""] {
            let utf16_len = text.encode_utf16().count();
            for offset in 0..=(utf16_len + 2) {
                for length in 0..=(utf16_len + 2) {
                    for kind in [MEK::Blockquote, MEK::ExpandableBlockquote] {
                        let entities = [MessageEntity { kind: kind.clone(), offset, length }];
                        let renderer = Renderer::new(text, &entities);
                        assert_eq!(
                            selected(&renderer, 0),
                            oracle_offsets(text, offset, length),
                            "text={text:?} offset={offset} length={length} kind={kind:?}"
                        );
                    }
                }
            }

            // Unsorted + overlapping multi-quote sets.
            let entities = [
                MessageEntity { kind: MEK::Blockquote, offset: utf16_len, length: 1 },
                MessageEntity { kind: MEK::ExpandableBlockquote, offset: 0, length: utf16_len },
                MessageEntity { kind: MEK::Blockquote, offset: 1, length: 1 },
            ];
            let renderer = Renderer::new(text, &entities);
            for (index, entity) in entities.iter().enumerate() {
                let mut expected = oracle_offsets(text, entity.offset, entity.length);
                let mut actual = selected(&renderer, index);
                expected.sort_unstable();
                actual.sort_unstable();
                assert_eq!(actual, expected, "text={text:?} entity={index}");
            }
        }
    }
}
