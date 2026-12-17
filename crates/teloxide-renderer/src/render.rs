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

/// Why [`Renderer::try_new`] rejected the entities.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InvalidEntityRange {
    /// `offset + length` overflowed `usize` for this entity.
    Overflow {
        /// Index of the offending entity in the input slice.
        entity_index: usize,
    },
    /// The entity range ends past the text's UTF-16 length.
    OutOfBounds {
        /// Index of the offending entity in the input slice.
        entity_index: usize,
        /// UTF-16 offset of the entity.
        offset: usize,
        /// UTF-16 length of the entity.
        length: usize,
        /// UTF-16 length of the text.
        text_utf16_len: usize,
    },
    /// The entity range is empty (`length == 0`): the supported domain
    /// for checked construction is non-empty semantic intervals only
    /// (a zero-length range would emit end-before-start markup).
    ZeroLength {
        /// Index of the offending entity in the input slice.
        entity_index: usize,
    },
    /// An endpoint (offset or offset+length) splits a surrogate pair:
    /// it is not a Unicode scalar boundary, so the requested semantic
    /// interval cannot be represented.
    SplitScalar {
        /// Index of the offending entity in the input slice.
        entity_index: usize,
        /// The offending UTF-16 endpoint.
        boundary: usize,
    },
    /// A zero text-mention user id.
    InvalidTextMentionUser {
        /// Index of the offending entity in the input slice.
        entity_index: usize,
        /// The invalid user id (zero).
        user_id: u64,
    },
}

impl std::fmt::Display for InvalidEntityRange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Overflow { entity_index } => {
                write!(f, "entity {entity_index} range overflows usize")
            }
            Self::OutOfBounds { entity_index, offset, length, text_utf16_len } => write!(
                f,
                "entity {entity_index} range {offset}..{} is outside text of UTF-16 length \
                 {text_utf16_len}",
                offset.saturating_add(*length),
            ),
            Self::ZeroLength { entity_index } => {
                write!(f, "entity {entity_index} has zero length")
            }
            Self::SplitScalar { entity_index, boundary } => {
                write!(f, "entity {entity_index} endpoint {boundary} splits a surrogate pair")
            }
            Self::InvalidTextMentionUser { entity_index, user_id } => {
                write!(f, "entity {entity_index} has non-positive text-mention user id {user_id}")
            }
        }
    }
}

impl std::error::Error for InvalidEntityRange {}

impl<'a> Renderer<'a> {
    /// Creates a new [`Renderer`] instance with given text and message
    /// entities.
    ///
    /// # Arguments
    ///
    /// - `text`: The input text to be parsed.
    /// - `entities`: The message entities (formatting, links, etc.) to be
    ///   applied to the text.
    ///
    /// Entities are assumed to be in range for `text` (as they are when
    /// they come from Telegram): offsets/lengths are UTF-16 positions and
    /// text-mention user ids are positive. Out-of-range values do not
    /// panic (arithmetic saturates and late tags flush at the end), but
    /// they can produce incorrect markup; use [`Renderer::try_new`] when
    /// entities may be invalid.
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

        // Index only the prefix that can contribute a mid-quote newline.
        let quote_end = entities
            .iter()
            .filter(|entity| {
                entity.length != 0
                    && matches!(entity.kind, MEK::Blockquote | MEK::ExpandableBlockquote)
            })
            .map(|entity| entity.offset.saturating_add(entity.length))
            .max()
            .unwrap_or_default();
        let newline_offsets: Vec<_> = text
            .encode_utf16()
            .take(quote_end)
            .enumerate()
            .filter_map(|(offset, unit)| (unit == u16::from(b'\n')).then_some(offset + 1))
            .collect();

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

            let range_end = entity.offset.saturating_add(entity.length);
            let mut end_kind = kind.clone();
            if matches!(kind, Kind::Blockquote | Kind::ExpandableBlockquote) {
                let start = newline_offsets.partition_point(|&off| off <= entity.offset);
                let offsets = &newline_offsets[start..];
                let end = offsets.partition_point(|&off| off < range_end);
                for new_line_offset in &offsets[..end] {
                    tags.push(Tag::mid_new_line(kind.clone(), *new_line_offset, index));
                }
                // TDLib includes the terminating LF in MarkdownV2 quote ranges.
                // It is not an interior line break: never prefix the next line.
                if matches!(kind, Kind::ExpandableBlockquote)
                    && offsets.get(end) == Some(&range_end)
                {
                    // Markdown closes before that LF, after nested end tags;
                    // HTML closes at the literal range end and keeps the LF inside.
                    tags.push(Tag::mid_new_line(
                        Kind::ExpandableBlockquoteEndBeforeLf,
                        range_end - 1,
                        index,
                    ));
                    end_kind = Kind::ExpandableBlockquoteEndAfterLf;
                }
            }

            tags.push(Tag::end(end_kind, range_end, index));
        }

        tags.sort_unstable_by(|left, right| left.cmp_position(right, entities));

        Self { text, tags, passthrough_entities }
    }

    /// Creates a new [`Renderer`] instance after validating entity
    /// ranges and text-mention user ids.
    ///
    /// Validation domain: every entity is a non-empty interval whose
    /// `offset + length` (checked, no overflow) lies within the UTF-16
    /// length of `text`, whose endpoints are Unicode scalar boundaries
    /// (never inside a surrogate pair), and every `TextMention` user id
    /// is nonzero. Valid inputs behave exactly as [`Renderer::new`].
    pub fn try_new(
        text: &'a str,
        entities: &'a [MessageEntity],
    ) -> Result<Self, InvalidEntityRange> {
        let units: Vec<u16> = text.encode_utf16().collect();
        let text_utf16_len = units.len();
        // A UTF-16 index is a scalar boundary unless it falls between a
        // high surrogate and its following low surrogate.
        let is_scalar_boundary = |index: usize| {
            index == 0
                || index == text_utf16_len
                || !(matches!(units[index - 1], 0xD800..=0xDBFF)
                    && matches!(units[index], 0xDC00..=0xDFFF))
        };
        for (entity_index, entity) in entities.iter().enumerate() {
            if entity.length == 0 {
                return Err(InvalidEntityRange::ZeroLength { entity_index });
            }
            let end = entity
                .offset
                .checked_add(entity.length)
                .ok_or(InvalidEntityRange::Overflow { entity_index })?;
            if end > text_utf16_len {
                return Err(InvalidEntityRange::OutOfBounds {
                    entity_index,
                    offset: entity.offset,
                    length: entity.length,
                    text_utf16_len,
                });
            }
            for boundary in [entity.offset, end] {
                if !is_scalar_boundary(boundary) {
                    return Err(InvalidEntityRange::SplitScalar { entity_index, boundary });
                }
            }
            if let MEK::TextMention { user } = &entity.kind {
                if user.id.0 == 0 {
                    return Err(InvalidEntityRange::InvalidTextMentionUser {
                        entity_index,
                        user_id: user.id.0,
                    });
                }
            }
        }
        Ok(Self::new(text, entities))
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
        // Audit B8-D32: chars inside Code/Pre spans use the code char
        // writer (MarkdownV2 escapes only `` ` `` and `\` there).
        // MidNewLine tags split spans per line but stay inside.
        let mut code_depth: usize = 0;

        for (idx, point) in self.text.encode_utf16().enumerate() {
            loop {
                match current_tag {
                    Some(tag) if tag.offset == idx => {
                        match (&tag.kind, tag.place) {
                            (Kind::Code | Kind::Pre(_), Place::Start) => code_depth += 1,
                            (Kind::Code | Kind::Pre(_), Place::End) => {
                                code_depth = code_depth.saturating_sub(1);
                            }
                            _ => {}
                        }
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

            if code_depth > 0 {
                (writer.write_code_char_fn)(ch, &mut buffer);
            } else {
                (writer.write_char_fn)(ch, &mut buffer);
            }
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
    fn unknown_entity_does_not_change_visible_text_or_known_formatting() {
        let unknown: MessageEntity = serde_json::from_str(
            r#"{"type":"future_kind","offset":1,"length":2,"extra":{"flag":true}}"#,
        )
        .unwrap();
        let bold = MessageEntity { kind: MEK::Bold, offset: 3, length: 1 };
        let text = "a😀β";
        let expected = Renderer::new(text, std::slice::from_ref(&bold));
        let entities = [unknown, bold.clone()];
        let actual = Renderer::new(text, &entities);
        assert_eq!(actual.as_html(), expected.as_html());
        assert_eq!(actual.as_markdown(), expected.as_markdown());
        assert_eq!(actual.as_html(), "a😀<b>β</b>");
    }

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
        assert_eq!(render.as_markdown(), "*Bold* _italic_ __<underline__\\_");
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
    fn markdown_code_and_pre_escape_only_backtick_and_backslash() {
        // Audit B8-D32: inside code/pre spans only `` ` `` and `\` may
        // be escaped (Telegram MarkdownV2); reserved chars like `.`,
        // `_`, `*` must pass through verbatim or code content corrupts.
        let text = r"a.b_c*d\e`f a.b_c";
        let entities = vec![
            MessageEntity { kind: MEK::Code, offset: 0, length: 11 },
            MessageEntity { kind: MEK::Pre { language: None }, offset: 12, length: 5 },
        ];
        let render = Renderer::new(text, &entities);
        assert_eq!(render.as_markdown(), "`a.b_c*d\\\\e\\`f` ```\na.b_c```");
        // HTML path unaffected (&<> escaping only).
        assert_eq!(render.as_html(), "<code>a.b_c*d\\e`f</code> <pre>a.b_c</pre>");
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
        assert_eq!(render.as_markdown(), "Some *bold _both* italics_");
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
            "*Hi* _how_ __are__ ~you~?\n*n**__~este~__d* [entities](https://t.me/) \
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
             ![time](tg://time?unix=1&format=x%26%22%29%5C) ```ru&\"\ncode```"
        );
    }

    #[test]
    fn blockquote_newline_selection_matches_skip_take_oracle() {
        // Independent oracle: per-quote skip/take over UTF-16 units,
        // excluding a terminating LF. Every bounded range — including
        // zero-length, out-of-bounds offsets/lengths, endpoints exactly
        // on newlines, unsorted and overlapping entity sets, and both
        // quote kinds — must select identical mid-newline offsets.
        fn oracle_offsets(text: &str, offset: usize, length: usize) -> Vec<usize> {
            text.encode_utf16()
                .enumerate()
                .skip(offset)
                .take(length)
                .filter_map(|(o, unit)| {
                    (unit == u16::from(b'\n') && o + 1 < offset.saturating_add(length))
                        .then_some(o + 1)
                })
                .collect()
        }

        fn selected(renderer: &Renderer<'_>, index: usize) -> Vec<usize> {
            renderer
                .tags
                .iter()
                .filter(|tag| {
                    tag.place == Place::MidNewLine
                        && tag.index == index
                        && matches!(tag.kind, Kind::Blockquote | Kind::ExpandableBlockquote)
                })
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

    fn user_json(id: u64) -> teloxide_core::types::User {
        serde_json::from_value(serde_json::json!({
            "id": id, "is_bot": false, "first_name": "User"
        }))
        .unwrap()
    }

    #[test]
    fn try_new_accepts_valid_entities() {
        let entities = [MessageEntity { kind: MEK::Bold, offset: 0, length: 4 }];
        let renderer = Renderer::try_new("Bold", &entities).unwrap();
        assert_eq!(renderer.as_html(), Renderer::new("Bold", &entities).as_html());
    }

    #[test]
    fn try_new_rejects_out_of_bounds_and_overflow() {
        // Offset beyond the text.
        let entities = [MessageEntity { kind: MEK::Bold, offset: 5, length: 1 }];
        assert!(matches!(
            Renderer::try_new("Bold", &entities),
            Err(InvalidEntityRange::OutOfBounds { entity_index: 0, .. })
        ));
        // Length running past the end.
        let entities = [MessageEntity { kind: MEK::Bold, offset: 2, length: 3 }];
        assert!(matches!(
            Renderer::try_new("Bold", &entities),
            Err(InvalidEntityRange::OutOfBounds { entity_index: 0, .. })
        ));
        // offset + length overflow.
        let entities = [MessageEntity { kind: MEK::Bold, offset: usize::MAX, length: 1 }];
        assert!(matches!(
            Renderer::try_new("Bold", &entities),
            Err(InvalidEntityRange::Overflow { entity_index: 0 })
        ));
        // UTF-16 length is the domain: "é" is one UTF-16 unit, "😀" is two.
        let entities = [MessageEntity { kind: MEK::Bold, offset: 0, length: 2 }];
        assert!(Renderer::try_new("é", &entities).is_err());
        assert!(Renderer::try_new("😀", &entities).is_ok());
    }

    #[test]
    fn try_new_rejects_zero_text_mention_user() {
        let entities =
            [MessageEntity { kind: MEK::TextMention { user: user_json(0) }, offset: 0, length: 4 }];
        assert!(matches!(
            Renderer::try_new("Bold", &entities),
            Err(InvalidEntityRange::InvalidTextMentionUser { entity_index: 0, user_id: 0 })
        ));
    }

    #[test]
    fn new_does_not_panic_on_zero_user_or_overflowing_length() {
        // Capacity sizing used `ilog10(0)` (panic) and end offsets used
        // unchecked addition (panic on overflow in debug). Both are now
        // arithmetic-safe in the infallible constructor.
        let mention =
            [MessageEntity { kind: MEK::TextMention { user: user_json(0) }, offset: 0, length: 4 }];
        let html = Renderer::new("Bold", &mention).as_html();
        assert!(html.contains("tg://user?id=0"), "{html}");

        let huge = [MessageEntity { kind: MEK::Bold, offset: 0, length: usize::MAX }];
        let html = Renderer::new("Bold", &huge).as_html();
        assert!(html.contains("Bold"), "{html}");
    }

    #[test]
    fn try_new_enforces_scalar_boundaries_and_nonempty_ranges() {
        // Every (offset, end) pair over representative texts: acceptance
        // must be exactly "non-empty interval with both endpoints on
        // Unicode scalar boundaries". This covers BMP ("é"), astral
        // ("😀", two UTF-16 units) and mixed content exhaustively.
        for text in ["a", "é", "😀", "a😀bé", "é😀x"] {
            // Independent oracle: sum the lengths of UTF-8 scalar values.
            let boundaries = text
                .chars()
                .scan(0, |offset, ch| {
                    *offset += ch.len_utf16();
                    Some(*offset)
                })
                .chain(std::iter::once(0))
                .collect::<Vec<_>>();
            let units = text.encode_utf16().count();
            for offset in 0..=units {
                for length in 0..=(units - offset) {
                    let entities = [MessageEntity { kind: MEK::Bold, offset, length }];
                    let result = Renderer::try_new(text, &entities);
                    let expected_ok = length > 0
                        && boundaries.contains(&offset)
                        && boundaries.contains(&(offset + length));
                    assert_eq!(
                        result.is_ok(),
                        expected_ok,
                        "text={text:?} offset={offset} length={length}"
                    );
                    if length == 0 && !expected_ok {
                        assert!(matches!(
                            result,
                            Err(InvalidEntityRange::ZeroLength { entity_index: 0 })
                        ));
                    }
                }
            }
        }
    }

    #[test]
    fn datetime_renders_negative_and_extreme_timestamps_exactly() {
        // Capacity estimation and both writers must handle the full i64
        // range (including i64::MIN) without temporary strings affecting
        // the emitted markup.
        for unix_time in [0_i64, -1, 1_647_531_900, i64::MIN, i64::MAX] {
            let text = "t";
            let entities = [MessageEntity {
                kind: MEK::DateTime { unix_time: Some(unix_time), date_time_format: None },
                offset: 0,
                length: 1,
            }];
            let renderer = Renderer::new(text, &entities);
            assert_eq!(
                renderer.as_html(),
                format!("<tg-time unix=\"{unix_time}\">t</tg-time>"),
                "{unix_time}"
            );
            assert_eq!(
                renderer.as_markdown(),
                format!("![t](tg://time?unix={unix_time})"),
                "{unix_time}"
            );
        }
    }
}
