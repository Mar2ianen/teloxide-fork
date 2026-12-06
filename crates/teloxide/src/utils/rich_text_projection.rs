//! Plain-text projection of wire rich messages and quotes (experimental).
//!
//! This module projects the wire-level [`RichMessage`] and [`TextQuote`]
//! models into plain text with explicit span and loss accounting. It works
//! directly on the wire model and never goes through the HTML or MarkdownV2
//! renderers, so no markup interpretation is involved: text is concatenated
//! as-is, block boundaries are recorded in both UTF-8 byte offsets and UTF-16
//! code units (the coordinate system of Telegram entities), and everything
//! that cannot be represented as text is reported through
//! [`ProjectionDiagnostic`] instead of being silently dropped.
//!
//! Conventions of the projection:
//!
//! - Top-level blocks are separated by `"\n"`; the text of each projected block
//!   (including text contributed by nested blocks, captions and credits) is
//!   covered by its [`ProjectedSpan`].
//! - Nested prose blocks (quotations, details, media containers) are separated
//!   by `"\n"`; blocks that project no text produce a diagnostic and contribute
//!   nothing.
//! - List items and table structure are preserved positionally: items and rows
//!   are separated by `"\n"` **by index** and table cells by `"\t"` **by
//!   index**, so leading, middle and trailing empty cells, rows and items
//!   appear as empty segments between the delimiters instead of disappearing. A
//!   list or table consisting only of delimiters is still projected: its
//!   structure is its content.
//! - A known block whose projection yields no text at all — including an empty
//!   paragraph, an empty caption, a divider, an anchor or a buttons block — is
//!   reported as [`ProjectionDiagnostic::TextlessBlock`]; empty text is never
//!   projected as a zero-width block.
//! - Known inline formatting objects (bold, links, mentions, custom emoji, ...)
//!   contribute their inner text; an inline anchor or button contributes
//!   nothing and is reported as a skipped inline object.
//! - Future Telegram block and inline object types (preserved by the wire model
//!   as unknown values) are reported as diagnostics; their text is not
//!   projected.
//! - Nesting deeper than [`MAX_PROJECTION_DEPTH`] is not traversed and produces
//!   a [`ProjectionDiagnostic::RecursionLimitExceeded`].
//!
//! The projection is lossy by design — it is a *projection*, not a
//! conversion. Every loss is explicit: a diagnostic or a documented
//! convention above, never silence.
//!
//! The projection value is an immutable snapshot: text and spans are only
//! meaningful as produced by [`project_rich_message`] and are exposed
//! through accessors, not mutable fields.

use std::ops::Range;

use crate::types::{RichBlock, RichBlockKind, RichMessage, RichText, RichTextObject, TextQuote};

/// Maximum block/inline nesting depth the projection traverses.
pub const MAX_PROJECTION_DEPTH: usize = 32;

/// A plain-text projection of a wire rich message.
///
/// The value is an immutable snapshot; access it through the accessors.
#[derive(Clone, Debug, PartialEq)]
pub struct RichTextProjection {
    text: String,
    blocks: Vec<ProjectedBlock>,
    is_rtl: Option<bool>,
    diagnostics: Vec<ProjectionDiagnostic>,
}

impl RichTextProjection {
    /// The concatenated plain text of all projected blocks (UTF-8).
    pub fn text(&self) -> &str {
        &self.text
    }

    /// One entry per projected top-level block, in projection order.
    pub fn blocks(&self) -> &[ProjectedBlock] {
        &self.blocks
    }

    /// The message-level right-to-left flag carried from the wire model.
    pub fn is_rtl(&self) -> Option<bool> {
        self.is_rtl
    }

    /// Unknown blocks, skipped inline objects, textless blocks and
    /// recursion-limit hits.
    pub fn diagnostics(&self) -> &[ProjectionDiagnostic] {
        &self.diagnostics
    }

    /// Consumes the projection into its parts.
    pub fn into_parts(
        self,
    ) -> (String, Vec<ProjectedBlock>, Option<bool>, Vec<ProjectionDiagnostic>) {
        (self.text, self.blocks, self.is_rtl, self.diagnostics)
    }
}

/// A projected top-level block of a rich message.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectedBlock {
    /// The semantic kind of the projected block.
    pub kind: ProjectedBlockKind,
    /// Where the block's text sits in [`RichTextProjection::text`].
    pub span: ProjectedSpan,
}

/// A semantic kind of a projected block.
#[derive(Clone, Debug, PartialEq)]
pub enum ProjectedBlockKind {
    Paragraph,
    Heading {
        size: u8,
    },
    Preformatted {
        language: Option<String>,
    },
    Footer,
    Blockquote,
    ExpandableBlockquote,
    Pullquote,
    Thinking,
    List,
    Table,
    Details,
    /// A caption projected as the only text of its media block.
    Caption,
    MathematicalExpression,
    /// A known block kind whose text is projected without a dedicated
    /// semantic kind (media containers and similar).
    Other {
        kind: &'static str,
    },
}

/// A range of projected text in both coordinate systems.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectedSpan {
    /// UTF-8 byte range into [`RichTextProjection::text`].
    pub bytes: Range<usize>,
    /// UTF-16 code-unit range (the coordinate system of Telegram entities).
    pub utf16: Range<usize>,
}

/// An explicit loss or unknown element encountered during projection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectionDiagnostic {
    /// A future Telegram block type preserved as an unknown wire value. Its
    /// text, if any, is not projected.
    UnknownBlock {
        /// The index of the block in [`RichMessage::blocks`].
        index: usize,
        /// The block's wire `type`, when present.
        kind: Option<String>,
    },
    /// A known block kind whose projection yielded no text at all: a
    /// structural block (divider, anchor, buttons) or a text block that is
    /// empty (an empty paragraph, an empty caption).
    TextlessBlock {
        /// The index of the block in [`RichMessage::blocks`].
        index: usize,
        /// The block's wire type name.
        kind: &'static str,
    },
    /// A future Telegram inline object type preserved as an unknown wire
    /// value. Its text is not projected.
    UnknownInlineObject {
        /// The index of the containing top-level block.
        block: usize,
        /// The object's wire `type`, when present.
        kind: Option<String>,
    },
    /// A known inline object whose text is not part of the message body.
    SkippedInlineObject {
        /// The index of the containing top-level block.
        block: usize,
        /// The object's wire type name.
        kind: &'static str,
    },
    /// Block or inline nesting deeper than [`MAX_PROJECTION_DEPTH`] was not
    /// traversed.
    RecursionLimitExceeded {
        /// The index of the containing top-level block.
        block: usize,
    },
}

/// A plain-text projection of a quoted message part.
///
/// The value is an immutable snapshot; access it through the accessors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextQuoteProjection {
    text: String,
    span: ProjectedSpan,
    position: u32,
    is_manual: bool,
}

impl TextQuoteProjection {
    /// The quote's plain text (UTF-8), verbatim from the wire model.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Where the quote text sits in [`TextQuoteProjection::text`].
    pub fn span(&self) -> &ProjectedSpan {
        &self.span
    }

    /// The quote's approximate position in the original message, in UTF-16
    /// code units, as reported by the wire model.
    pub fn position(&self) -> u32 {
        self.position
    }

    /// Whether the quote was chosen manually by the message sender.
    pub fn is_manual(&self) -> bool {
        self.is_manual
    }
}

/// Projects a wire rich message into plain text with spans and diagnostics.
pub fn project_rich_message(message: &RichMessage) -> RichTextProjection {
    let mut cursor = Cursor::default();
    let mut blocks = Vec::new();
    let mut diagnostics = Vec::new();

    for (index, block) in message.blocks.iter().enumerate() {
        // One append-only cursor per top-level block: nested content appends
        // directly into it, so nesting adds no copies and no repeated UTF-16
        // accounting.
        let mut block_cursor = Cursor::default();
        let kind = project_block(&mut block_cursor, block, index, 0, &mut diagnostics);

        if block_cursor.text.is_empty() {
            continue;
        }

        // Separate top-level blocks; the separator belongs to the
        // projection text, not to either block's span.
        if !cursor.text.is_empty() {
            cursor.push_str("\n");
        }

        let bytes = cursor.text.len()..cursor.text.len() + block_cursor.text.len();
        let utf16 = cursor.utf16_len..cursor.utf16_len + block_cursor.utf16_len;
        cursor.append(&block_cursor);

        blocks.push(ProjectedBlock {
            kind: kind.unwrap_or(ProjectedBlockKind::Other { kind: "unknown" }),
            span: ProjectedSpan { bytes, utf16 },
        });
    }

    RichTextProjection { text: cursor.text, blocks, is_rtl: message.is_rtl, diagnostics }
}

/// Projects a quoted message part into plain text with its span.
pub fn project_text_quote(quote: &TextQuote) -> TextQuoteProjection {
    let utf16_len = quote.text.chars().map(char::len_utf16).sum();
    TextQuoteProjection {
        span: ProjectedSpan { bytes: 0..quote.text.len(), utf16: 0..utf16_len },
        text: quote.text.clone(),
        position: quote.position,
        is_manual: quote.is_manual,
    }
}

/// An append-only text accumulator that tracks UTF-16 length in parallel.
#[derive(Default)]
struct Cursor {
    text: String,
    utf16_len: usize,
}

impl Cursor {
    fn push_str(&mut self, text: &str) {
        self.text.push_str(text);
        self.utf16_len += text.chars().map(char::len_utf16).sum::<usize>();
    }

    fn append(&mut self, other: &Cursor) {
        self.text.push_str(&other.text);
        self.utf16_len += other.utf16_len;
    }

    /// Inserts a separator between the text accumulated so far and the text
    /// appended starting at `position` (used by nested prose blocks, whose
    /// emptiness is only known after they are projected).
    fn insert_separator_at(&mut self, position: usize) {
        self.text.insert(position, '\n');
        self.utf16_len += 1;
    }
}

/// Projects one block into `cursor`, returning its semantic kind when the
/// block contributed text.
///
/// `index` is the index of the containing top-level block in the wire
/// message; diagnostics produced by nested content reference it.
fn project_block(
    cursor: &mut Cursor,
    block: &RichBlock,
    index: usize,
    depth: usize,
    diagnostics: &mut Vec<ProjectionDiagnostic>,
) -> Option<ProjectedBlockKind> {
    let kind_value = match block {
        RichBlock::Unknown(value) => {
            diagnostics.push(ProjectionDiagnostic::UnknownBlock {
                index,
                kind: value.get("type").and_then(|kind| kind.as_str()).map(str::to_owned),
            });
            return None;
        }
        RichBlock::Known(kind_value) => kind_value,
    };

    let start = cursor.text.len();
    let kind = project_known_block(cursor, kind_value, index, depth, diagnostics);

    if cursor.text.len() == start {
        // A known block that contributed no text is an explicit loss, never
        // a zero-width projection.
        diagnostics.push(ProjectionDiagnostic::TextlessBlock {
            index,
            kind: rich_block_kind_name(kind_value),
        });
        None
    } else {
        kind
    }
}

/// Projects the content of a known block kind into `cursor`.
fn project_known_block(
    cursor: &mut Cursor,
    kind: &RichBlockKind,
    index: usize,
    depth: usize,
    diagnostics: &mut Vec<ProjectionDiagnostic>,
) -> Option<ProjectedBlockKind> {
    match kind {
        RichBlockKind::Paragraph(block) => {
            project_inline(cursor, &block.text, index, depth, diagnostics);
            Some(ProjectedBlockKind::Paragraph)
        }
        RichBlockKind::Heading(block) => {
            project_inline(cursor, &block.text, index, depth, diagnostics);
            Some(ProjectedBlockKind::Heading { size: block.size })
        }
        RichBlockKind::Pre(block) => {
            project_inline(cursor, &block.text, index, depth, diagnostics);
            Some(ProjectedBlockKind::Preformatted { language: block.language.clone() })
        }
        RichBlockKind::Footer(block) => {
            project_inline(cursor, &block.text, index, depth, diagnostics);
            Some(ProjectedBlockKind::Footer)
        }
        RichBlockKind::Thinking(block) => {
            project_inline(cursor, &block.text, index, depth, diagnostics);
            Some(ProjectedBlockKind::Thinking)
        }
        RichBlockKind::MathematicalExpression(block) => {
            cursor.push_str(&block.expression);
            Some(ProjectedBlockKind::MathematicalExpression)
        }
        RichBlockKind::Blockquote(quotation) => {
            project_nested_blocks(cursor, &quotation.blocks, index, depth, diagnostics);
            project_credit(cursor, &quotation.credit, index, depth, diagnostics);
            Some(ProjectedBlockKind::Blockquote)
        }
        RichBlockKind::ExpandableBlockquote(quotation) => {
            project_nested_blocks(cursor, &quotation.blocks, index, depth, diagnostics);
            project_credit(cursor, &quotation.credit, index, depth, diagnostics);
            Some(ProjectedBlockKind::ExpandableBlockquote)
        }
        RichBlockKind::Pullquote(quotation) => {
            project_inline(cursor, &quotation.text, index, depth, diagnostics);
            project_credit(cursor, &quotation.credit, index, depth, diagnostics);
            Some(ProjectedBlockKind::Pullquote)
        }
        RichBlockKind::List(list) => {
            // Items are separated positionally: empty items appear as empty
            // segments between delimiters.
            for (item_index, item) in list.items.iter().enumerate() {
                if item_index > 0 {
                    cursor.push_str("\n");
                }
                cursor.push_str(&item.label);
                project_nested_blocks(cursor, &item.blocks, index, depth, diagnostics);
            }
            Some(ProjectedBlockKind::List)
        }
        RichBlockKind::Details(details) => {
            project_inline(cursor, &details.summary, index, depth, diagnostics);
            project_nested_blocks(cursor, &details.blocks, index, depth, diagnostics);
            Some(ProjectedBlockKind::Details)
        }
        RichBlockKind::Table(table) => {
            if let Some(caption) = &table.caption {
                project_inline(cursor, caption, index, depth, diagnostics);
            }
            // Rows and cells are separated positionally: empty rows and
            // cells appear as empty segments between delimiters.
            for (row_index, row) in table.cells.iter().enumerate() {
                if row_index > 0 {
                    cursor.push_str("\n");
                }
                for (cell_index, cell) in row.iter().enumerate() {
                    if cell_index > 0 {
                        cursor.push_str("\t");
                    }
                    if let Some(text) = &cell.text {
                        project_inline(cursor, text, index, depth, diagnostics);
                    }
                }
            }
            Some(ProjectedBlockKind::Table)
        }
        RichBlockKind::Collage(container) => {
            project_caption(cursor, &container.caption, index, depth, diagnostics);
            project_nested_blocks(cursor, &container.blocks, index, depth, diagnostics);
            Some(ProjectedBlockKind::Other { kind: "collage" })
        }
        RichBlockKind::Slideshow(container) => {
            project_caption(cursor, &container.caption, index, depth, diagnostics);
            project_nested_blocks(cursor, &container.blocks, index, depth, diagnostics);
            Some(ProjectedBlockKind::Other { kind: "slideshow" })
        }
        RichBlockKind::Document(block) => {
            project_media_caption(cursor, &block.caption, index, depth, diagnostics);
            Some(ProjectedBlockKind::Caption)
        }
        RichBlockKind::Map(block) => {
            project_media_caption(cursor, &block.caption, index, depth, diagnostics);
            Some(ProjectedBlockKind::Caption)
        }
        RichBlockKind::Animation(block) => {
            project_media_caption(cursor, &block.caption, index, depth, diagnostics);
            Some(ProjectedBlockKind::Caption)
        }
        RichBlockKind::Audio(block) => {
            project_media_caption(cursor, &block.caption, index, depth, diagnostics);
            Some(ProjectedBlockKind::Caption)
        }
        RichBlockKind::Photo(block) => {
            project_media_caption(cursor, &block.caption, index, depth, diagnostics);
            Some(ProjectedBlockKind::Caption)
        }
        RichBlockKind::Video(block) => {
            project_media_caption(cursor, &block.caption, index, depth, diagnostics);
            Some(ProjectedBlockKind::Caption)
        }
        RichBlockKind::VoiceNote(block) => {
            project_media_caption(cursor, &block.caption, index, depth, diagnostics);
            Some(ProjectedBlockKind::Caption)
        }
        RichBlockKind::Buttons(_) | RichBlockKind::Divider(_) | RichBlockKind::Anchor(_) => {
            // Contributes no text; the empty check in `project_block`
            // reports the loss with the exact wire type name.
            None
        }
    }
}

/// The wire type name of a known block kind, used in diagnostics.
fn rich_block_kind_name(kind: &RichBlockKind) -> &'static str {
    match kind {
        RichBlockKind::Paragraph(_) => "paragraph",
        RichBlockKind::Heading(_) => "heading",
        RichBlockKind::Pre(_) => "pre",
        RichBlockKind::Footer(_) => "footer",
        RichBlockKind::Divider(_) => "divider",
        RichBlockKind::MathematicalExpression(_) => "mathematical_expression",
        RichBlockKind::Anchor(_) => "anchor",
        RichBlockKind::List(_) => "list",
        RichBlockKind::Blockquote(_) => "blockquote",
        RichBlockKind::ExpandableBlockquote(_) => "expandable_blockquote",
        RichBlockKind::Pullquote(_) => "pullquote",
        RichBlockKind::Collage(_) => "collage",
        RichBlockKind::Slideshow(_) => "slideshow",
        RichBlockKind::Table(_) => "table",
        RichBlockKind::Buttons(_) => "buttons",
        RichBlockKind::Document(_) => "document",
        RichBlockKind::Details(_) => "details",
        RichBlockKind::Map(_) => "map",
        RichBlockKind::Animation(_) => "animation",
        RichBlockKind::Audio(_) => "audio",
        RichBlockKind::Photo(_) => "photo",
        RichBlockKind::Video(_) => "video",
        RichBlockKind::VoiceNote(_) => "voice_note",
        RichBlockKind::Thinking(_) => "thinking",
    }
}

/// Projects the caption of a media block.
fn project_media_caption(
    cursor: &mut Cursor,
    caption: &Option<crate::types::RichBlockCaption>,
    index: usize,
    depth: usize,
    diagnostics: &mut Vec<ProjectionDiagnostic>,
) {
    if let Some(caption) = caption {
        if !cursor.text.is_empty() {
            cursor.push_str("\n");
        }
        project_inline(cursor, &caption.text, index, depth, diagnostics);
        project_credit(cursor, &caption.credit, index, depth, diagnostics);
    }
}

fn project_caption(
    cursor: &mut Cursor,
    caption: &Option<crate::types::RichBlockCaption>,
    index: usize,
    depth: usize,
    diagnostics: &mut Vec<ProjectionDiagnostic>,
) {
    project_media_caption(cursor, caption, index, depth, diagnostics);
}

fn project_credit(
    cursor: &mut Cursor,
    credit: &Option<RichText>,
    index: usize,
    depth: usize,
    diagnostics: &mut Vec<ProjectionDiagnostic>,
) {
    if let Some(credit) = credit {
        if !cursor.text.is_empty() {
            cursor.push_str("\n");
        }
        project_inline(cursor, credit, index, depth, diagnostics);
    }
}

/// Projects nested blocks of a container block, separated by `"\n"`.
///
/// Blocks that contribute no text produce their own diagnostics and no
/// separator, so prose structure is not littered with blank lines.
fn project_nested_blocks(
    cursor: &mut Cursor,
    blocks: &[RichBlock],
    index: usize,
    depth: usize,
    diagnostics: &mut Vec<ProjectionDiagnostic>,
) {
    if depth >= MAX_PROJECTION_DEPTH {
        diagnostics.push(ProjectionDiagnostic::RecursionLimitExceeded { block: index });
        return;
    }

    let mut have_content = !cursor.text.is_empty();
    for block in blocks {
        let start = cursor.text.len();
        let kind = project_block(cursor, block, index, depth + 1, diagnostics);
        if kind.is_none() {
            continue;
        }
        if have_content {
            // The block's text is already appended; insert the separator
            // between the accumulated text and this block's text.
            cursor.insert_separator_at(start);
        }
        have_content = true;
    }
}

/// Projects inline rich text, keeping the semantic content of known objects.
fn project_inline(
    cursor: &mut Cursor,
    rich_text: &RichText,
    block: usize,
    depth: usize,
    diagnostics: &mut Vec<ProjectionDiagnostic>,
) {
    match rich_text {
        RichText::Text(text) => cursor.push_str(text),
        RichText::List(items) => {
            if depth >= MAX_PROJECTION_DEPTH {
                diagnostics.push(ProjectionDiagnostic::RecursionLimitExceeded { block });
                return;
            }
            for item in items {
                project_inline(cursor, item, block, depth + 1, diagnostics);
            }
        }
        RichText::Object(object) => {
            project_inline_object(cursor, object, block, depth, diagnostics)
        }
    }
}

fn project_inline_object(
    cursor: &mut Cursor,
    object: &RichTextObject,
    block: usize,
    depth: usize,
    diagnostics: &mut Vec<ProjectionDiagnostic>,
) {
    // Formatting wrappers and link-like objects contribute their inner text.
    macro_rules! inner {
        ($object:expr) => {{
            project_inline(cursor, &$object.text, block, depth, diagnostics);
        }};
    }

    match object {
        RichTextObject::Bold(object) => inner!(object),
        RichTextObject::Italic(object) => inner!(object),
        RichTextObject::Underline(object) => inner!(object),
        RichTextObject::Strikethrough(object) => inner!(object),
        RichTextObject::Spoiler(object) => inner!(object),
        RichTextObject::Subscript(object) => inner!(object),
        RichTextObject::Superscript(object) => inner!(object),
        RichTextObject::Marked(object) => inner!(object),
        RichTextObject::Code(object) => inner!(object),
        RichTextObject::DateTime(object) => inner!(object),
        RichTextObject::TextMention(object) => inner!(object),
        RichTextObject::Url(object) => inner!(object),
        RichTextObject::EmailAddress(object) => inner!(object),
        RichTextObject::PhoneNumber(object) => inner!(object),
        RichTextObject::BankCardNumber(object) => inner!(object),
        RichTextObject::TonAddress(object) => inner!(object),
        RichTextObject::Mention(object) => inner!(object),
        RichTextObject::Hashtag(object) => inner!(object),
        RichTextObject::Cashtag(object) => inner!(object),
        RichTextObject::BotCommand(object) => inner!(object),
        RichTextObject::AnchorLink(object) => inner!(object),
        RichTextObject::Reference(object) => inner!(object),
        RichTextObject::ReferenceLink(object) => inner!(object),
        RichTextObject::CustomEmoji(object) => cursor.push_str(&object.alternative_text),
        RichTextObject::MathematicalExpression(object) => cursor.push_str(&object.expression),
        RichTextObject::Anchor(_) => {
            diagnostics.push(ProjectionDiagnostic::SkippedInlineObject { block, kind: "anchor" });
        }
        RichTextObject::Button(_) => {
            diagnostics.push(ProjectionDiagnostic::SkippedInlineObject { block, kind: "button" });
        }
        RichTextObject::Unknown(value) => {
            diagnostics.push(ProjectionDiagnostic::UnknownInlineObject {
                block,
                kind: value.get("type").and_then(|kind| kind.as_str()).map(str::to_owned),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{RichBlockParagraph, RichBlockSectionHeading};

    fn paragraph(text: &str) -> RichBlock {
        RichBlock::Known(Box::new(RichBlockKind::Paragraph(RichBlockParagraph {
            text: RichText::Text(text.to_owned()),
        })))
    }

    fn utf16_of(text: &str) -> usize {
        text.chars().map(char::len_utf16).sum()
    }

    /// Every projected span must slice the same substring in both coordinate
    /// systems.
    fn assert_spans_consistent(projection: &RichTextProjection) {
        let utf16: Vec<u16> = projection.text().encode_utf16().collect();
        for block in projection.blocks() {
            assert_eq!(
                &projection.text()[block.span.bytes.clone()],
                String::from_utf16(&utf16[block.span.utf16.clone()])
                    .expect("the span must be on UTF-16 boundaries"),
                "span mismatch for {:?}",
                block.kind
            );
        }
    }

    #[test]
    fn paragraphs_are_joined_with_recorded_spans() {
        let message = RichMessage {
            blocks: vec![paragraph("first"), paragraph("second")],
            is_rtl: Some(false),
        };

        let projection = project_rich_message(&message);

        assert_eq!(projection.text(), "first\nsecond");
        assert_eq!(projection.blocks().len(), 2);
        assert_eq!(projection.blocks()[0].span, ProjectedSpan { bytes: 0..5, utf16: 0..5 });
        assert_eq!(projection.blocks()[1].span, ProjectedSpan { bytes: 6..12, utf16: 6..12 });
        assert!(projection.diagnostics().is_empty());
        assert_spans_consistent(&projection);
    }

    #[test]
    fn multibyte_text_spans_agree_in_both_coordinate_systems() {
        // Emoji are 4 UTF-8 bytes / 2 UTF-16 units; CJK are 3 bytes / 1 unit.
        let message = RichMessage {
            blocks: vec![paragraph("🦀🎉"), paragraph("日本語"), paragraph("tail")],
            is_rtl: None,
        };

        let projection = project_rich_message(&message);

        assert_eq!(projection.text(), "🦀🎉\n日本語\ntail");
        assert_eq!(projection.blocks()[0].span.bytes, 0..8);
        assert_eq!(projection.blocks()[0].span.utf16, 0..4);
        assert_eq!(projection.blocks()[1].span.bytes, 9..18);
        assert_eq!(projection.blocks()[1].span.utf16, 5..8);
        assert_eq!(projection.blocks()[2].span.bytes, 19..23);
        assert_eq!(projection.blocks()[2].span.utf16, 9..13);
        assert_spans_consistent(&projection);
    }

    #[test]
    fn formatting_objects_keep_their_text_without_diagnostics() {
        let message = RichMessage {
            blocks: vec![RichBlock::Known(Box::new(RichBlockKind::Paragraph(
                RichBlockParagraph {
                    text: RichText::List(vec![
                        RichText::Text("plain ".to_owned()),
                        RichText::Object(RichTextObject::Bold(crate::types::RichTextBold::new(
                            "bold",
                        ))),
                        RichText::Text(" <b>not markup</b> **not markdown**".to_owned()),
                    ]),
                },
            )))],
            is_rtl: None,
        };

        let projection = project_rich_message(&message);

        assert_eq!(projection.text(), "plain bold <b>not markup</b> **not markdown**");
        assert!(projection.diagnostics().is_empty());
        assert_spans_consistent(&projection);
    }

    #[test]
    fn unknown_block_is_reported_and_skipped() {
        let message = RichMessage {
            blocks: vec![
                paragraph("before"),
                RichBlock::Unknown(serde_json::json!({ "type": "hologram", "data": "x" })),
                paragraph("after"),
            ],
            is_rtl: None,
        };

        let projection = project_rich_message(&message);

        assert_eq!(projection.text(), "before\nafter");
        assert_eq!(
            projection.diagnostics(),
            [ProjectionDiagnostic::UnknownBlock { index: 1, kind: Some("hologram".to_owned()) }]
        );
        assert_spans_consistent(&projection);
    }

    #[test]
    fn unknown_inline_object_is_reported_and_skipped() {
        let message = RichMessage {
            blocks: vec![RichBlock::Known(Box::new(RichBlockKind::Paragraph(
                RichBlockParagraph {
                    text: RichText::List(vec![
                        RichText::Text("a ".to_owned()),
                        RichText::Object(RichTextObject::Unknown(
                            serde_json::json!({ "type": "sticker_ref", "id": 1 }),
                        )),
                        RichText::Text(" b".to_owned()),
                    ]),
                },
            )))],
            is_rtl: None,
        };

        let projection = project_rich_message(&message);

        assert_eq!(projection.text(), "a  b");
        assert_eq!(
            projection.diagnostics(),
            [ProjectionDiagnostic::UnknownInlineObject {
                block: 0,
                kind: Some("sticker_ref".to_owned())
            }]
        );
        assert_spans_consistent(&projection);
    }

    #[test]
    fn inline_anchor_and_button_are_reported_as_skipped() {
        let message = RichMessage {
            blocks: vec![RichBlock::Known(Box::new(RichBlockKind::Paragraph(
                RichBlockParagraph {
                    text: RichText::List(vec![
                        RichText::Object(RichTextObject::Anchor(crate::types::RichTextAnchor {
                            name: "top".to_owned(),
                        })),
                        RichText::Text("body".to_owned()),
                        RichText::Object(RichTextObject::Button(crate::types::RichTextButton {
                            button: Box::new(crate::types::RichMessageButton::new("click me")),
                        })),
                    ]),
                },
            )))],
            is_rtl: None,
        };

        let projection = project_rich_message(&message);

        assert_eq!(projection.text(), "body");
        assert_eq!(
            projection.diagnostics(),
            [
                ProjectionDiagnostic::SkippedInlineObject { block: 0, kind: "anchor" },
                ProjectionDiagnostic::SkippedInlineObject { block: 0, kind: "button" },
            ]
        );
    }

    #[test]
    fn textless_known_blocks_are_reported() {
        let divider = serde_json::from_value::<RichBlock>(serde_json::json!({ "type": "divider" }))
            .expect("the divider must deserialize");
        let buttons = serde_json::from_value::<RichBlock>(serde_json::json!({
            "type": "buttons",
            "buttons": [{ "text": "click", "url": "https://example.com" }]
        }))
        .expect("the buttons block must deserialize");

        let message =
            RichMessage { blocks: vec![paragraph("text"), divider, buttons], is_rtl: None };

        let projection = project_rich_message(&message);

        assert_eq!(projection.text(), "text");
        assert_eq!(
            projection.diagnostics(),
            [
                ProjectionDiagnostic::TextlessBlock { index: 1, kind: "divider" },
                ProjectionDiagnostic::TextlessBlock { index: 2, kind: "buttons" },
            ]
        );
    }

    #[test]
    fn empty_known_text_blocks_are_reported_as_textless() {
        let message = RichMessage { blocks: vec![paragraph(""), paragraph("real")], is_rtl: None };

        let projection = project_rich_message(&message);

        // The empty paragraph is not projected as a zero-width block.
        assert_eq!(projection.text(), "real");
        assert_eq!(projection.blocks().len(), 1);
        assert_eq!(
            projection.diagnostics(),
            [ProjectionDiagnostic::TextlessBlock { index: 0, kind: "paragraph" }]
        );
    }

    #[test]
    fn media_block_with_caption_projects_the_caption() {
        let photo = serde_json::from_value::<RichBlock>(serde_json::json!({
            "type": "photo",
            "photo": [],
            "caption": {
                "text": "a caption 📷",
                "credit": "by someone"
            }
        }))
        .expect("the photo block must deserialize");

        let message = RichMessage { blocks: vec![photo], is_rtl: None };
        let projection = project_rich_message(&message);

        // "a caption 📷" is 14 bytes / 12 UTF-16 units; the credit adds
        // "\nby someone".
        assert_eq!(projection.text(), "a caption 📷\nby someone");
        assert_eq!(projection.blocks()[0].kind, ProjectedBlockKind::Caption);
        assert_eq!(projection.blocks()[0].span.bytes, 0..25);
        assert_eq!(projection.blocks()[0].span.utf16, 0..23);
        assert!(projection.diagnostics().is_empty());
        assert_spans_consistent(&projection);
    }

    #[test]
    fn media_block_without_caption_is_reported_as_textless() {
        let photo = serde_json::from_value::<RichBlock>(serde_json::json!({
            "type": "photo",
            "photo": []
        }))
        .expect("the photo block must deserialize");

        let message = RichMessage { blocks: vec![paragraph("text"), photo], is_rtl: None };

        let projection = project_rich_message(&message);

        assert_eq!(projection.text(), "text");
        assert_eq!(
            projection.diagnostics(),
            [ProjectionDiagnostic::TextlessBlock { index: 1, kind: "photo" }]
        );
    }

    #[test]
    fn heading_and_pre_kinds_are_preserved() {
        let message = RichMessage {
            blocks: vec![
                RichBlock::Known(Box::new(RichBlockKind::Heading(RichBlockSectionHeading {
                    text: RichText::Text("title".to_owned()),
                    size: 2,
                }))),
                RichBlock::Known(Box::new(RichBlockKind::Pre(
                    crate::types::RichBlockPreformatted {
                        text: RichText::Text("let x = 1;".to_owned()),
                        language: Some("rust".to_owned()),
                    },
                ))),
            ],
            is_rtl: None,
        };

        let projection = project_rich_message(&message);

        assert_eq!(projection.blocks()[0].kind, ProjectedBlockKind::Heading { size: 2 });
        assert_eq!(
            projection.blocks()[1].kind,
            ProjectedBlockKind::Preformatted { language: Some("rust".to_owned()) }
        );
        assert_eq!(projection.text(), "title\nlet x = 1;");
        assert_spans_consistent(&projection);
    }

    #[test]
    fn blockquote_projects_nested_blocks_and_credit() {
        let blockquote = serde_json::from_value::<RichBlock>(serde_json::json!({
            "type": "blockquote",
            "blocks": [
                { "type": "paragraph", "text": "quoted" }
            ],
            "credit": "author"
        }))
        .expect("the blockquote must deserialize");

        let message = RichMessage { blocks: vec![blockquote], is_rtl: None };
        let projection = project_rich_message(&message);

        assert_eq!(projection.text(), "quoted\nauthor");
        assert_eq!(projection.blocks()[0].kind, ProjectedBlockKind::Blockquote);
        assert!(projection.diagnostics().is_empty());
        assert_spans_consistent(&projection);
    }

    #[test]
    fn nested_loss_accounting_is_indexed_by_the_top_level_block() {
        let blockquote = serde_json::from_value::<RichBlock>(serde_json::json!({
            "type": "blockquote",
            "blocks": [
                { "type": "paragraph", "text": "quoted" },
                { "type": "divider" },
                { "type": "paragraph", "text": "more" }
            ]
        }))
        .expect("the blockquote must deserialize");

        let message = RichMessage { blocks: vec![paragraph("outer"), blockquote], is_rtl: None };
        let projection = project_rich_message(&message);

        assert_eq!(projection.text(), "outer\nquoted\nmore");
        assert_eq!(
            projection.diagnostics(),
            [ProjectionDiagnostic::TextlessBlock { index: 1, kind: "divider" }]
        );
        assert_spans_consistent(&projection);
    }

    #[test]
    fn table_preserves_leading_empty_cells_and_rows_positionally() {
        let table = serde_json::from_value::<RichBlock>(serde_json::json!({
            "type": "table",
            "cells": [
                [ { "text": null, "align": "left", "valign": "top" } ],
                [ { "text": "a", "align": "left", "valign": "top" },
                  { "text": "b", "align": "left", "valign": "top" } ],
                [ { "text": null, "align": "left", "valign": "top" },
                  { "text": "d", "align": "left", "valign": "top" } ]
            ]
        }))
        .expect("the table must deserialize");

        let message = RichMessage { blocks: vec![table], is_rtl: None };
        let projection = project_rich_message(&message);

        // The leading empty row and the leading empty cell are preserved as
        // empty segments between the positional delimiters.
        assert_eq!(projection.text(), "\na\tb\n\td");
        assert_eq!(projection.blocks()[0].kind, ProjectedBlockKind::Table);
        assert!(projection.diagnostics().is_empty());
        assert_spans_consistent(&projection);
    }

    #[test]
    fn list_preserves_empty_items_positionally() {
        let list = serde_json::from_value::<RichBlock>(serde_json::json!({
            "type": "list",
            "items": [
                { "label": "1.", "blocks": [ { "type": "paragraph", "text": "one" } ] },
                { "label": "2.", "blocks": [] },
                { "label": "3.", "blocks": [ { "type": "paragraph", "text": "three" } ] }
            ]
        }))
        .expect("the list must deserialize");

        let message = RichMessage { blocks: vec![list], is_rtl: None };
        let projection = project_rich_message(&message);

        assert_eq!(projection.text(), "1.\none\n2.\n3.\nthree");
        assert_eq!(projection.blocks()[0].kind, ProjectedBlockKind::List);
        assert!(projection.diagnostics().is_empty());
        assert_spans_consistent(&projection);
    }

    fn blockquote_chain(depth: usize) -> RichBlock {
        let mut block = serde_json::from_value::<RichBlock>(serde_json::json!({
            "type": "paragraph", "text": "core"
        }))
        .expect("the paragraph must deserialize");
        for _ in 0..depth {
            block = serde_json::from_value::<RichBlock>(serde_json::json!({
                "type": "blockquote",
                "blocks": [ serde_json::to_value(&block).expect("re-serialization") ]
            }))
            .expect("the blockquote must deserialize");
        }
        block
    }

    #[test]
    fn nesting_within_the_limit_is_projected() {
        let message = RichMessage { blocks: vec![blockquote_chain(10)], is_rtl: None };
        let projection = project_rich_message(&message);

        assert!(projection.text().contains("core"));
        assert!(projection.diagnostics().iter().all(|diagnostic| !matches!(
            diagnostic,
            ProjectionDiagnostic::RecursionLimitExceeded { .. }
        )));
    }

    #[test]
    fn deep_nesting_is_bounded_by_the_recursion_limit() {
        // A blockquote chain deeper than MAX_PROJECTION_DEPTH: the core is
        // beyond the traversal bound and is therefore not projected; the
        // bound hit is reported.
        let message =
            RichMessage { blocks: vec![blockquote_chain(MAX_PROJECTION_DEPTH + 5)], is_rtl: None };
        let projection = project_rich_message(&message);

        assert!(!projection.text().contains("core"));
        assert!(projection.diagnostics().iter().any(|diagnostic| matches!(
            diagnostic,
            ProjectionDiagnostic::RecursionLimitExceeded { block: 0 }
        )));
    }

    #[test]
    fn empty_message_projects_to_empty_text() {
        let message = RichMessage { blocks: vec![], is_rtl: Some(true) };

        let projection = project_rich_message(&message);

        assert_eq!(projection.text(), "");
        assert!(projection.blocks().is_empty());
        assert!(projection.diagnostics().is_empty());
        assert_eq!(projection.is_rtl(), Some(true));
    }

    #[test]
    fn text_quote_projection_records_both_coordinate_systems() {
        let quote = TextQuote {
            text: " quoted 🦀 ".to_owned(),
            entities: Vec::new(),
            rich_texts: None,
            position: 42,
            is_manual: true,
        };

        let projection = project_text_quote(&quote);

        assert_eq!(projection.text(), " quoted 🦀 ");
        assert_eq!(projection.span().bytes, 0..quote.text.len());
        assert_eq!(projection.span().utf16, 0..utf16_of(" quoted 🦀 "));
        assert_eq!(projection.position(), 42);
        assert!(projection.is_manual());
    }
}
