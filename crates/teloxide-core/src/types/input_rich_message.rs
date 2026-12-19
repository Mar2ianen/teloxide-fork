use crate::types::{
    InputFile, InputFileLike, InputMediaAnimation, InputMediaAudio, InputMediaDocument,
    InputMediaPhoto, InputMediaVideo, Location, MessageEntity, ParseMode, RichBlockCaption,
    RichBlockTableCell, RichMessageButton, RichText,
};
use serde::{de, Deserialize, Deserializer, Serialize};

macro_rules! rich_wire_struct {
    (
        $(#[$meta:meta])*
        pub struct $name:ident => $wire:ident {
            $(
                $(#[$field_meta:meta])*
                pub $field:ident: $public_ty:ty => $wire_ty:ty => $convert:path;
            )*
        }
    ) => {
        $(#[$meta])*
        pub struct $name {
            $(
                $(#[$field_meta])*
                pub $field: $public_ty,
            )*
        }

        #[derive(Deserialize)]
        struct $wire {
            $(
                $(#[$field_meta])*
                pub $field: $wire_ty,
            )*
        }

        impl From<$wire> for $name {
            fn from(_wire: $wire) -> Self {
                Self {
                    $($field: $convert(_wire.$field),)*
                }
            }
        }
    };
}

// A single spelling table drives the public serializer and private wire
// decoder. The fast path selects the payload from a leading `type` field and
// decodes its fields as typed values; later tags use a raw-value fallback.
macro_rules! rich_tagged_input {
    (
        $(#[$meta:meta])*
        pub enum $name:ident => $wire:ident {
            $($(#[$attr:meta])* $variant:ident($payload:ty => $wire_payload:ty) => $tag:literal),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Serialize)]
        #[cfg_attr(test, derive(schemars::JsonSchema))]
        #[serde(tag = "type")]
        pub enum $name {
            $($(#[$attr])* #[serde(rename = $tag)] $variant($payload)),+
        }

        tagged_wire! {
            enum $wire {
                $($(#[$attr])* $variant($wire_payload) => $tag),+
            }
        }

        impl From<$wire> for $name {
            fn from(wire: $wire) -> Self {
                match wire {
                    $($wire::$variant(payload) => Self::$variant(payload.into())),+
                }
            }
        }
    };
}

/// Describes a rich message to be sent.
///
/// The source fields are private, so every constructor selects exactly one of
/// HTML, Markdown, or typed blocks. Method-specific static constraints can be
/// checked with [`ValidateWith<RichMessageContext>`] before dispatch. This
/// validation does not prove that Telegram will accept permissions or other
/// server-side capabilities.
///
/// JSON decoding is supported through [`crate::types::InputMessageContent`]. It
/// cannot recover local upload bytes or resolve `attach://` references.
///
/// [`ValidateWith<RichMessageContext>`]: crate::requests::ValidateWith
/// [`RichMessageContext`]: crate::requests::RichMessageContext
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichMessage {
    blocks: Option<Vec<InputRichBlock>>,
    html: Option<String>,
    markdown: Option<String>,
    /// Media referenced by `tg://photo`, `tg://video`, `tg://audio`, or
    /// `tg://document` links.
    pub media: Option<Vec<InputRichMessageMedia>>,
    /// Show the rich message right-to-left.
    pub is_rtl: Option<bool>,
    /// Skip automatic entity detection.
    pub skip_entity_detection: Option<bool>,
}

impl InputRichMessage {
    /// Creates a rich message from HTML.
    pub fn html(content: impl Into<String>) -> Self {
        Self {
            blocks: None,
            html: Some(content.into()),
            markdown: None,
            media: None,
            is_rtl: None,
            skip_entity_detection: None,
        }
    }

    /// Creates a rich message from Markdown.
    pub fn markdown(content: impl Into<String>) -> Self {
        Self {
            blocks: None,
            html: None,
            markdown: Some(content.into()),
            media: None,
            is_rtl: None,
            skip_entity_detection: None,
        }
    }

    /// Creates a rich message from typed blocks.
    ///
    /// Files nested in media blocks are collected for multipart uploads.
    pub fn blocks(blocks: impl IntoIterator<Item = InputRichBlock>) -> Self {
        Self {
            blocks: Some(blocks.into_iter().collect()),
            html: None,
            markdown: None,
            media: None,
            is_rtl: None,
            skip_entity_detection: None,
        }
    }

    /// Sets media referenced by rich-message links.
    pub fn media(mut self, media: impl IntoIterator<Item = InputRichMessageMedia>) -> Self {
        self.media = Some(media.into_iter().collect());
        self
    }

    /// Sets right-to-left display.
    pub const fn rtl(mut self, is_rtl: bool) -> Self {
        self.is_rtl = Some(is_rtl);
        self
    }

    /// Controls automatic entity detection.
    pub const fn skip_entity_detection(mut self, skip: bool) -> Self {
        self.skip_entity_detection = Some(skip);
        self
    }

    fn files(&self) -> impl Iterator<Item = &InputFile> {
        self.media.iter().flatten().flat_map(InputRichMessageMedia::files)
    }

    fn files_mut(&mut self) -> impl Iterator<Item = &mut InputFile> {
        self.media.iter_mut().flatten().flat_map(InputRichMessageMedia::files_mut)
    }

    /// Returns the block source, if this message was constructed from blocks.
    pub fn blocks_ref(&self) -> Option<&[InputRichBlock]> {
        self.blocks.as_deref()
    }

    /// Returns the HTML source, if this message was constructed from HTML.
    pub fn html_ref(&self) -> Option<&str> {
        self.html.as_deref()
    }

    /// Returns the Markdown source, if this message was constructed from
    /// Markdown.
    pub fn markdown_ref(&self) -> Option<&str> {
        self.markdown.as_deref()
    }
}

#[derive(Deserialize)]
struct WireInputRichMessage {
    blocks: Option<Vec<WireInputRichBlock>>,
    html: Option<String>,
    markdown: Option<String>,
    media: Option<Vec<WireInputRichMessageMedia>>,
    is_rtl: Option<bool>,
    skip_entity_detection: Option<bool>,
}

struct WireInputRichMessageObject(WireInputRichMessage);

impl<'de> Deserialize<'de> for WireInputRichMessageObject {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct Object;

        impl<'de> de::Visitor<'de> for Object {
            type Value = WireInputRichMessage;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a rich message object")
            }

            fn visit_map<A>(self, map: A) -> Result<Self::Value, A::Error>
            where
                A: de::MapAccess<'de>,
            {
                WireInputRichMessage::deserialize(de::value::MapAccessDeserializer::new(map))
            }
        }

        deserializer.deserialize_map(Object).map(Self)
    }
}

impl InputRichMessage {
    pub(crate) fn from_wire(text: &str) -> serde_json::Result<Self> {
        super::unique_json_value::validate_unique_json_keys(text)?;
        let WireInputRichMessageObject(wire) = serde_json::from_str(text)?;
        Self::from_wire_fields(wire)
    }

    pub(crate) fn from_buffered_value(value: serde_json::Value) -> serde_json::Result<Self> {
        let WireInputRichMessageObject(wire) = serde_json::from_value(value)?;
        Self::from_wire_fields(wire)
    }

    fn from_wire_fields<E>(wire: WireInputRichMessage) -> Result<Self, E>
    where
        E: de::Error,
    {
        let mut message = match (wire.blocks, wire.html, wire.markdown) {
            (Some(blocks), None, None) => {
                Self::blocks(blocks.into_iter().map(InputRichBlock::from))
            }
            (None, Some(html), None) => Self::html(html),
            (None, None, Some(markdown)) => Self::markdown(markdown),
            _ => {
                return Err(de::Error::custom("expected exactly one of blocks, html, or markdown"))
            }
        };
        message.media =
            wire.media.map(|media| media.into_iter().map(InputRichMessageMedia::from).collect());
        message.is_rtl = wire.is_rtl;
        message.skip_entity_detection = wire.skip_entity_detection;
        Ok(message)
    }
}

impl InputFileLike for InputRichMessage {
    fn copy_into(&self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.visit_file_refs(&mut |file| file.copy_into(only_attachments, into));
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.visit_files_mut(&mut |file| file.move_into(only_attachments, into));
    }

    fn visit_file_refs<'a>(&'a self, visit: &mut dyn FnMut(&'a InputFile)) -> bool {
        self.files().for_each(&mut *visit);
        self.blocks.visit_file_refs(visit)
    }

    fn visit_files_mut(&mut self, visit: &mut dyn FnMut(&mut InputFile)) {
        self.files_mut().for_each(&mut *visit);
        self.blocks.visit_files_mut(visit);
    }
}
rich_wire_struct! {
    /// A media element embedded in an outgoing rich message.
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichMessageMedia => WireInputRichMessageMedia {
        /// Identifier used by a `tg://photo`, `tg://video`, `tg://audio`, or
        /// `tg://document` link.
        pub id: String => String => rich_identity;
        /// The referenced media.
        pub media: InputRichMessageMediaContent => WireInputRichMessageMediaContent
            => std::convert::Into::into;
    }
}

impl InputRichMessageMedia {
    pub fn new(id: impl Into<String>, media: InputRichMessageMediaContent) -> Self {
        Self { id: id.into(), media }
    }

    fn files(&self) -> impl Iterator<Item = &InputFile> {
        self.media.files()
    }

    fn files_mut(&mut self) -> impl Iterator<Item = &mut InputFile> {
        self.media.files_mut()
    }
}

rich_tagged_input! {
    /// Media kinds supported inside rich messages.
    pub enum InputRichMessageMediaContent => WireInputRichMessageMediaContent {
        Animation(InputMediaAnimation => super::input_media::WireInputMediaAnimation) => "animation",
        Audio(InputMediaAudio => super::input_media::WireInputMediaAudio) => "audio",
        Document(InputMediaDocument => super::input_media::WireInputMediaDocument) => "document",
        Photo(InputMediaPhoto => super::input_media::WireInputMediaPhoto) => "photo",
        Video(InputMediaVideo => super::input_media::WireInputMediaVideo) => "video",
        VoiceNote(InputMediaVoiceNote => WireInputMediaVoiceNote) => "voice_note",
    }
}

impl InputRichMessageMediaContent {
    fn files(&self) -> impl Iterator<Item = &InputFile> {
        let (media, thumbnail, cover) = match self {
            Self::Photo(media) => (&media.media, None, None),
            Self::Audio(media) => (&media.media, media.thumbnail.as_ref(), None),
            Self::Document(media) => (&media.media, media.thumbnail.as_ref(), None),
            Self::Animation(media) => (&media.media, media.thumbnail.as_ref(), None),
            Self::Video(media) => (&media.media, media.thumbnail.as_ref(), media.cover.as_ref()),
            Self::VoiceNote(media) => (&media.media, None, None),
        };
        std::iter::once(media).chain(thumbnail).chain(cover)
    }

    fn files_mut(&mut self) -> impl Iterator<Item = &mut InputFile> {
        let (media, thumbnail, cover) = match self {
            Self::Photo(media) => (&mut media.media, None, None),
            Self::Audio(media) => (&mut media.media, media.thumbnail.as_mut(), None),
            Self::Document(media) => (&mut media.media, media.thumbnail.as_mut(), None),
            Self::Animation(media) => (&mut media.media, media.thumbnail.as_mut(), None),
            Self::Video(media) => {
                (&mut media.media, media.thumbnail.as_mut(), media.cover.as_mut())
            }
            Self::VoiceNote(media) => (&mut media.media, None, None),
        };
        std::iter::once(media).chain(thumbnail).chain(cover)
    }
}

rich_wire_struct! {
    /// A voice-note media element used in a rich message.
    #[serde_with::skip_serializing_none]
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputMediaVoiceNote => WireInputMediaVoiceNote {
        pub media: InputFile => super::input_media::WireFileReference => std::convert::Into::into;
        pub caption: Option<String> => Option<String> => rich_identity;
        pub parse_mode: Option<ParseMode> => Option<ParseMode> => rich_identity;
        pub caption_entities: Option<Vec<MessageEntity>> => Option<Vec<MessageEntity>>
            => rich_identity;
        pub duration: Option<u32> => Option<u32> => rich_identity;
    }
}

impl InputMediaVoiceNote {
    pub const fn new(media: InputFile) -> Self {
        Self { media, caption: None, parse_mode: None, caption_entities: None, duration: None }
    }

    pub fn caption(mut self, caption: impl Into<String>) -> Self {
        self.caption = Some(caption.into());
        self
    }

    pub const fn parse_mode(mut self, parse_mode: ParseMode) -> Self {
        self.parse_mode = Some(parse_mode);
        self
    }

    pub fn caption_entities(mut self, entities: impl IntoIterator<Item = MessageEntity>) -> Self {
        self.caption_entities = Some(entities.into_iter().collect());
        self
    }

    pub const fn duration(mut self, duration: u32) -> Self {
        self.duration = Some(duration);
        self
    }
}

impl InputFileLike for InputMediaVoiceNote {
    fn copy_into(&self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.visit_file_refs(&mut |file| file.copy_into(only_attachments, into));
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.visit_files_mut(&mut |file| file.move_into(only_attachments, into));
    }

    fn visit_file_refs<'a>(&'a self, visit: &mut dyn FnMut(&'a InputFile)) -> bool {
        self.media.visit_file_refs(visit)
    }

    fn visit_files_mut(&mut self, visit: &mut dyn FnMut(&mut InputFile)) {
        self.media.visit_files_mut(visit);
    }
}
rich_tagged_input! {
    /// A block in an outgoing rich message.
    pub enum InputRichBlock => WireInputRichBlock {
        Paragraph(InputRichBlockParagraph => WireInputRichBlockParagraph) => "paragraph",
        Heading(InputRichBlockSectionHeading => WireInputRichBlockSectionHeading) => "heading",
        Pre(InputRichBlockPreformatted => WireInputRichBlockPreformatted) => "pre",
        Footer(InputRichBlockFooter => WireInputRichBlockFooter) => "footer",
        Divider(InputRichBlockDivider => WireInputRichBlockDivider) => "divider",
        MathematicalExpression(
            InputRichBlockMathematicalExpression => WireInputRichBlockMathematicalExpression
        ) => "mathematical_expression",
        Anchor(InputRichBlockAnchor => WireInputRichBlockAnchor) => "anchor",
        List(InputRichBlockList => WireInputRichBlockList) => "list",
        Blockquote(InputRichBlockBlockQuotation => WireInputRichBlockBlockQuotation) => "blockquote",
        ExpandableBlockquote(
            InputRichBlockExpandableBlockQuotation => WireInputRichBlockExpandableBlockQuotation
        ) => "expandable_blockquote",
        Pullquote(InputRichBlockPullQuotation => WireInputRichBlockPullQuotation) => "pullquote",
        Collage(InputRichBlockCollage => WireInputRichBlockCollage) => "collage",
        Slideshow(InputRichBlockSlideshow => WireInputRichBlockSlideshow) => "slideshow",
        Table(InputRichBlockTable => WireInputRichBlockTable) => "table",
        Buttons(InputRichBlockButtons => WireInputRichBlockButtons) => "buttons",
        Document(InputRichBlockDocument => WireInputRichBlockDocument) => "document",
        Details(InputRichBlockDetails => WireInputRichBlockDetails) => "details",
        Map(InputRichBlockMap => WireInputRichBlockMap) => "map",
        Animation(InputRichBlockAnimation => WireInputRichBlockAnimation) => "animation",
        Audio(InputRichBlockAudio => WireInputRichBlockAudio) => "audio",
        Photo(InputRichBlockPhoto => WireInputRichBlockPhoto) => "photo",
        Video(InputRichBlockVideo => WireInputRichBlockVideo) => "video",
        VoiceNote(InputRichBlockVoiceNote => WireInputRichBlockVoiceNote) => "voice_note",
        /// Only valid when sending a rich message draft.
        Thinking(InputRichBlockThinking => WireInputRichBlockThinking) => "thinking",
    }
}

// Keep the occurrence scan and attachment extraction on the same leaves.
macro_rules! visit_rich_block {
    ($value:expr, $method:ident, $visit:expr, $empty:expr) => {
        match $value {
            Self::List(value) => value.items.$method($visit),
            Self::Blockquote(value) => value.blocks.$method($visit),
            Self::ExpandableBlockquote(value) => value.blocks.$method($visit),
            Self::Collage(value) => value.blocks.$method($visit),
            Self::Slideshow(value) => value.blocks.$method($visit),
            Self::Details(value) => value.blocks.$method($visit),
            Self::Buttons(_) => $empty,
            Self::Document(value) => value.document.$method($visit),
            Self::Animation(value) => value.animation.$method($visit),
            Self::Audio(value) => value.audio.$method($visit),
            Self::Photo(value) => value.photo.$method($visit),
            Self::Video(value) => value.video.$method($visit),
            Self::VoiceNote(value) => value.voice_note.$method($visit),
            Self::Paragraph(_)
            | Self::Heading(_)
            | Self::Pre(_)
            | Self::Footer(_)
            | Self::Divider(_)
            | Self::MathematicalExpression(_)
            | Self::Anchor(_)
            | Self::Pullquote(_)
            | Self::Table(_)
            | Self::Map(_)
            | Self::Thinking(_) => $empty,
        }
    };
}

impl InputFileLike for InputRichBlock {
    fn copy_into(&self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.visit_file_refs(&mut |file| file.copy_into(only_attachments, into));
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.visit_files_mut(&mut |file| file.move_into(only_attachments, into));
    }

    fn visit_file_refs<'a>(&'a self, visit: &mut dyn FnMut(&'a InputFile)) -> bool {
        visit_rich_block!(self, visit_file_refs, visit, true)
    }

    fn visit_files_mut(&mut self, visit: &mut dyn FnMut(&mut InputFile)) {
        visit_rich_block!(self, visit_files_mut, visit, ());
    }
}
fn rich_identity<T>(value: T) -> T {
    value
}

fn rich_blocks_to_public(blocks: Vec<WireInputRichBlock>) -> Vec<InputRichBlock> {
    blocks.into_iter().map(InputRichBlock::from).collect()
}

fn rich_list_items_to_public(
    items: Vec<WireInputRichBlockListItem>,
) -> Vec<InputRichBlockListItem> {
    items.into_iter().map(InputRichBlockListItem::from).collect()
}

rich_wire_struct! {
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockParagraph => WireInputRichBlockParagraph {
        pub text: RichText => RichText => rich_identity;
    }
}

rich_wire_struct! {
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockFooter => WireInputRichBlockFooter {
        pub text: RichText => RichText => rich_identity;
    }
}

rich_wire_struct! {
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockSectionHeading => WireInputRichBlockSectionHeading {
        pub text: RichText => RichText => rich_identity;
        pub size: u8 => u8 => rich_identity;
    }
}

rich_wire_struct! {
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockPreformatted => WireInputRichBlockPreformatted {
        pub text: RichText => RichText => rich_identity;
        pub language: Option<String> => Option<String> => rich_identity;
    }
}

rich_wire_struct! {
    #[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockDivider => WireInputRichBlockDivider {}
}

rich_wire_struct! {
    #[derive(Clone, Debug, Eq, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockMathematicalExpression => WireInputRichBlockMathematicalExpression {
        pub expression: String => String => rich_identity;
    }
}

rich_wire_struct! {
    #[derive(Clone, Debug, Eq, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockAnchor => WireInputRichBlockAnchor {
        pub name: String => String => rich_identity;
    }
}

rich_wire_struct! {
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockList => WireInputRichBlockList {
        pub items: Vec<InputRichBlockListItem> => Vec<WireInputRichBlockListItem>
            => rich_list_items_to_public;
    }
}

rich_wire_struct! {
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockListItem => WireInputRichBlockListItem {
        pub blocks: Vec<InputRichBlock> => Vec<WireInputRichBlock> => rich_blocks_to_public;
        pub has_checkbox: Option<bool> => Option<bool> => rich_identity;
        pub is_checked: Option<bool> => Option<bool> => rich_identity;
        pub value: Option<i64> => Option<i64> => rich_identity;
        #[serde(rename = "type")]
        pub type_field: Option<String> => Option<String> => rich_identity;
    }
}

impl InputFileLike for InputRichBlockListItem {
    fn copy_into(&self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.visit_file_refs(&mut |file| file.copy_into(only_attachments, into));
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.visit_files_mut(&mut |file| file.move_into(only_attachments, into));
    }

    fn visit_file_refs<'a>(&'a self, visit: &mut dyn FnMut(&'a InputFile)) -> bool {
        self.blocks.visit_file_refs(visit)
    }

    fn visit_files_mut(&mut self, visit: &mut dyn FnMut(&mut InputFile)) {
        self.blocks.visit_files_mut(visit);
    }
}
rich_wire_struct! {
    #[serde_with::skip_serializing_none]
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockBlockQuotation => WireInputRichBlockBlockQuotation {
        pub blocks: Vec<InputRichBlock> => Vec<WireInputRichBlock> => rich_blocks_to_public;
        #[serde(skip_serializing_if = "Option::is_none")]
        pub credit: Option<RichText> => Option<RichText> => rich_identity;
    }
}

rich_wire_struct! {
    #[serde_with::skip_serializing_none]
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockExpandableBlockQuotation
        => WireInputRichBlockExpandableBlockQuotation {
        pub blocks: Vec<InputRichBlock> => Vec<WireInputRichBlock> => rich_blocks_to_public;
        #[serde(skip_serializing_if = "Option::is_none")]
        pub credit: Option<RichText> => Option<RichText> => rich_identity;
    }
}

rich_wire_struct! {
    #[serde_with::skip_serializing_none]
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockPullQuotation => WireInputRichBlockPullQuotation {
        pub text: RichText => RichText => rich_identity;
        #[serde(skip_serializing_if = "Option::is_none")]
        pub credit: Option<RichText> => Option<RichText> => rich_identity;
    }
}

rich_wire_struct! {
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockCollage => WireInputRichBlockCollage {
        pub blocks: Vec<InputRichBlock> => Vec<WireInputRichBlock> => rich_blocks_to_public;
        pub caption: Option<RichBlockCaption> => Option<RichBlockCaption> => rich_identity;
    }
}

rich_wire_struct! {
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockSlideshow => WireInputRichBlockSlideshow {
        pub blocks: Vec<InputRichBlock> => Vec<WireInputRichBlock> => rich_blocks_to_public;
        pub caption: Option<RichBlockCaption> => Option<RichBlockCaption> => rich_identity;
    }
}

rich_wire_struct! {
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockTable => WireInputRichBlockTable {
        pub cells: Vec<Vec<RichBlockTableCell>> => Vec<Vec<RichBlockTableCell>>
            => rich_identity;
        pub is_bordered: Option<bool> => Option<bool> => rich_identity;
        pub is_striped: Option<bool> => Option<bool> => rich_identity;
        pub is_compact: Option<bool> => Option<bool> => rich_identity;
        pub caption: Option<RichText> => Option<RichText> => rich_identity;
    }
}

rich_wire_struct! {
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockButtons => WireInputRichBlockButtons {
        pub buttons: Vec<RichMessageButton> => Vec<RichMessageButton> => rich_identity;
        pub align: Option<String> => Option<String> => rich_identity;
    }
}

impl InputRichBlockButtons {
    /// Creates a rich-message buttons block.
    pub fn new(buttons: impl IntoIterator<Item = RichMessageButton>) -> Self {
        Self { buttons: buttons.into_iter().collect(), align: None }
    }

    /// Sets the native alignment for the buttons block.
    #[must_use]
    pub fn align(mut self, align: impl Into<String>) -> Self {
        self.align = Some(align.into());
        self
    }
}

rich_wire_struct! {
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockDocument => WireInputRichBlockDocument {
        pub document: InputMediaDocument => super::input_media::WireInputMediaDocument
            => std::convert::Into::into;
        pub caption: Option<RichBlockCaption> => Option<RichBlockCaption> => rich_identity;
    }
}

rich_wire_struct! {
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockDetails => WireInputRichBlockDetails {
        pub summary: RichText => RichText => rich_identity;
        pub blocks: Vec<InputRichBlock> => Vec<WireInputRichBlock> => rich_blocks_to_public;
        pub is_open: Option<bool> => Option<bool> => rich_identity;
    }
}

rich_wire_struct! {
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockMap => WireInputRichBlockMap {
        pub location: Location => Location => rich_identity;
        pub zoom: Option<u8> => Option<u8> => rich_identity;
        pub width: Option<u32> => Option<u32> => rich_identity;
        pub height: Option<u32> => Option<u32> => rich_identity;
        pub caption: Option<RichBlockCaption> => Option<RichBlockCaption> => rich_identity;
    }
}

rich_wire_struct! {
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockAnimation => WireInputRichBlockAnimation {
        pub animation: InputMediaAnimation => super::input_media::WireInputMediaAnimation
            => std::convert::Into::into;
        pub caption: Option<RichBlockCaption> => Option<RichBlockCaption> => rich_identity;
    }
}

rich_wire_struct! {
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockAudio => WireInputRichBlockAudio {
        pub audio: InputMediaAudio => super::input_media::WireInputMediaAudio
            => std::convert::Into::into;
        pub caption: Option<RichBlockCaption> => Option<RichBlockCaption> => rich_identity;
    }
}

rich_wire_struct! {
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockPhoto => WireInputRichBlockPhoto {
        pub photo: InputMediaPhoto => super::input_media::WireInputMediaPhoto
            => std::convert::Into::into;
        pub caption: Option<RichBlockCaption> => Option<RichBlockCaption> => rich_identity;
    }
}

rich_wire_struct! {
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockVideo => WireInputRichBlockVideo {
        pub video: InputMediaVideo => super::input_media::WireInputMediaVideo
            => std::convert::Into::into;
        pub caption: Option<RichBlockCaption> => Option<RichBlockCaption> => rich_identity;
    }
}

rich_wire_struct! {
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockVoiceNote => WireInputRichBlockVoiceNote {
        pub voice_note: InputMediaVoiceNote => WireInputMediaVoiceNote => std::convert::Into::into;
        pub caption: Option<RichBlockCaption> => Option<RichBlockCaption> => rich_identity;
    }
}

rich_wire_struct! {
    /// Only valid in `sendRichMessageDraft`.
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct InputRichBlockThinking => WireInputRichBlockThinking {
        pub text: RichText => RichText => rich_identity;
    }
}

/// Rich message content used by inline, guest, and Web App query results.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichMessageContent {
    /// Rich message payload.
    pub rich_message: InputRichMessage,
}

impl InputRichMessageContent {
    /// Wraps a rich message as inline-query message content.
    pub const fn new(rich_message: InputRichMessage) -> Self {
        Self { rich_message }
    }
}

impl InputFileLike for InputRichMessageContent {
    fn copy_into(&self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.visit_file_refs(&mut |file| file.copy_into(only_attachments, into));
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.visit_files_mut(&mut |file| file.move_into(only_attachments, into));
    }

    fn visit_file_refs<'a>(&'a self, visit: &mut dyn FnMut(&'a InputFile)) -> bool {
        self.rich_message.visit_file_refs(visit)
    }

    fn visit_files_mut(&mut self, visit: &mut dyn FnMut(&mut InputFile)) {
        self.rich_message.visit_files_mut(visit);
    }
}
/// Result of a chat join request query.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ChatJoinRequestQueryResult {
    Approve,
    Decline,
    Queue,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::FileId;

    fn decode_rich(wire: &str) -> serde_json::Result<InputRichMessage> {
        InputRichMessage::from_wire(wire)
    }

    #[test]
    fn rich_html_serializes_without_unused_variants() {
        let value = serde_json::to_value(
            InputRichMessage::html("<b>hello</b>").rtl(true).skip_entity_detection(true),
        )
        .unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "html": "<b>hello</b>",
                "is_rtl": true,
                "skip_entity_detection": true
            })
        );
    }

    #[test]
    fn rich_textual_sources_decode_with_remote_media_references() {
        for source in ["html", "markdown"] {
            let input = serde_json::json!({
                (source): "text",
                "is_rtl": false,
                "skip_entity_detection": true,
                "media": [
                    {"id": "photo", "media": {"type": "photo", "media": "https://example.invalid/photo.jpg"}},
                    {"id": "voice", "media": {"type": "voice_note", "media": "opaque-file_id"}}
                ]
            });
            let rich = decode_rich(&input.to_string()).unwrap();
            assert_eq!(rich.html_ref(), (source == "html").then_some("text"));
            assert_eq!(rich.markdown_ref(), (source == "markdown").then_some("text"));
            assert_eq!(
                rich.files().cloned().collect::<Vec<_>>(),
                [
                    InputFile::url("https://example.invalid/photo.jpg".parse().unwrap()),
                    InputFile::file_id(FileId("opaque-file_id".to_owned()))
                ]
            );
            assert_eq!(serde_json::to_value(rich).unwrap(), input);
        }
    }

    #[test]
    fn rich_nested_blocks_preserve_fractional_coordinates_and_file_references() {
        let wire = r#"{"blocks":[{"type":"details","summary":"details","blocks":[
            {"type":"map","location":{"latitude":12.25,"longitude":3.125},"zoom":10,"width":200,"height":120},
            {"type":"video","video":{"media":"video-id","thumbnail":"thumb-id","cover":"https://example.invalid/cover.jpg"}}
        ]}]}"#;
        let rich = decode_rich(wire).unwrap();
        let value = serde_json::to_value(&rich).unwrap();
        let nested = &value["blocks"][0]["blocks"];
        assert_eq!(nested[0]["location"]["latitude"], 12.25);
        assert_eq!(nested[0]["location"]["longitude"], 3.125);
        assert_eq!(nested[1]["video"]["thumbnail"], "thumb-id");
        assert_eq!(nested[1]["video"]["cover"], "https://example.invalid/cover.jpg");
        assert_eq!(decode_rich(&value.to_string()).unwrap(), rich);
    }

    #[test]
    fn rich_wire_rejects_marker_numeric_fields_and_duplicate_decoded_keys() {
        for wire in [
            r#"{"blocks":[{"type":"map","location":{"latitude":{"$serde_json::private::Number":"12.5"},"longitude":3.125},"zoom":10,"width":200,"height":120}]}"#,
            r#"{"blocks":[{"type":"map","location":{"latitude":12.5,"\u006catitude":13.5,"longitude":3.125},"zoom":10,"width":200,"height":120}]}"#,
            r#"{"blocks":[{"type":"paragraph","\u0074ype":"paragraph","text":"text"}]}"#,
            r#"{"blocks":[{"type":"paragraph","text":"text"}],"future":{"nested":1,"nested":2}}"#,
        ] {
            assert!(decode_rich(wire).is_err(), "{wire}");
        }
    }

    #[test]
    fn rich_decoding_rejects_missing_or_conflicting_sources_and_invalid_tags() {
        for wire in [
            r#"{}"#,
            r#"[null,"html",null,null,null,null]"#,
            r#"{"html":"text","blocks":[]}"#,
            r#"{"blocks":[{"type":"unrecognized"}]}"#,
            r#"{"blocks":[{"type":"paragraph","type":"paragraph","text":"text"}]}"#,
        ] {
            assert!(decode_rich(wire).is_err(), "{wire}");
        }
    }

    #[test]
    fn rich_json_does_not_reconstruct_outbound_uploads() {
        let message = InputRichMessage::html("text").media([InputRichMessageMedia::new(
            "document",
            InputRichMessageMediaContent::Document(InputMediaDocument::new(InputFile::memory(
                "local bytes",
            ))),
        )]);
        let wire = serde_json::to_string(&message).unwrap();
        let error = decode_rich(&wire).unwrap_err();
        assert!(error.to_string().contains("attach://"), "{error}");

        for path in ["file:///tmp/sample", "/tmp/sample"] {
            let input = serde_json::json!({
                "blocks": [{"type":"document", "document": {"media": path}}]
            });
            assert!(decode_rich(&input.to_string()).is_err());
        }
    }

    #[test]
    fn nested_media_files_are_collected() {
        let message = InputRichMessage::blocks([InputRichBlock::Details(InputRichBlockDetails {
            summary: RichText::from("files"),
            blocks: vec![InputRichBlock::Video(InputRichBlockVideo {
                video: InputMediaVideo::new(InputFile::memory("video"))
                    .thumbnail(InputFile::memory("thumbnail"))
                    .cover(InputFile::memory("cover")),
                caption: None,
            })],
            is_open: None,
        })]);

        let value = serde_json::to_value(&message).unwrap();
        assert!(value["blocks"][0]["blocks"][0]["video"]["media"]
            .as_str()
            .unwrap()
            .starts_with("attach://"));

        let mut files = Vec::new();
        message.copy_into(false, &mut |file| files.push(file));
        assert_eq!(files.len(), 3);
    }

    #[test]
    fn expandable_quote_collects_nested_uploads_for_copy_and_move() {
        fn rich_message() -> InputRichMessage {
            InputRichMessage::blocks([InputRichBlock::ExpandableBlockquote(
                InputRichBlockExpandableBlockQuotation {
                    blocks: vec![
                        InputRichBlock::Photo(InputRichBlockPhoto {
                            photo: InputMediaPhoto::new(InputFile::memory("photo")),
                            caption: None,
                        }),
                        InputRichBlock::Details(InputRichBlockDetails {
                            summary: RichText::from("nested"),
                            blocks: vec![InputRichBlock::Video(InputRichBlockVideo {
                                video: InputMediaVideo::new(InputFile::memory("video"))
                                    .thumbnail(InputFile::memory("thumbnail")),
                                caption: None,
                            })],
                            is_open: None,
                        }),
                    ],
                    credit: None,
                },
            )])
        }

        let mut copied = Vec::new();
        rich_message().copy_into(false, &mut |file| copied.push(file));
        assert_eq!(copied.len(), 3, "copy_into must descend into expandable quotes");

        let mut message = rich_message();
        let mut moved = Vec::new();
        message.move_into(false, &mut |file| moved.push(file));
        assert_eq!(moved.len(), 3, "move_into must descend into expandable quotes");
    }

    #[test]
    fn voice_note_media_uses_official_type_tag() {
        let media = InputRichMessageMedia::new(
            "voice",
            InputRichMessageMediaContent::VoiceNote(InputMediaVoiceNote::new(InputFile::file_id(
                FileId("voice-file".to_owned()),
            ))),
        );
        let value = serde_json::to_value(media).unwrap();
        assert_eq!(value["id"], "voice");
        assert_eq!(value["media"]["type"], "voice_note");
        assert_eq!(value["media"]["media"], "voice-file");
    }

    #[test]
    fn document_media_collects_media_and_thumbnail_files() {
        let media = InputRichMessageMedia::new(
            "document",
            InputRichMessageMediaContent::Document(
                InputMediaDocument::new(InputFile::memory("document"))
                    .thumbnail(InputFile::memory("thumbnail")),
            ),
        );
        let message =
            InputRichMessage::html(r#"<img src="tg://document?id=document">"#).media([media]);
        let mut files = Vec::new();
        message.copy_into(false, &mut |file| files.push(file));
        assert_eq!(files.len(), 2);
    }

    #[test]
    fn message_generation_stopped_accepts_numeric_and_string_draft_ids() {
        let chat = serde_json::json!({"id": 7, "type": "private", "first_name": "User"});
        for draft_id in [serde_json::json!(42), serde_json::json!("42")] {
            let value = serde_json::from_value::<crate::types::MessageGenerationStopped>(
                serde_json::json!({"chat": chat.clone(), "draft_id": draft_id}),
            )
            .unwrap();
            assert_eq!(value.draft_id, 42);
        }
    }

    #[test]
    fn rich_media_content_files_visit_distinct_files_in_field_order() {
        let (m, t, c) = (
            InputFile::memory(vec![1_u8]).file_name("m"),
            InputFile::memory(vec![2_u8]).file_name("t"),
            InputFile::memory(vec![3_u8]).file_name("c"),
        );
        let expected = vec![m.id().to_owned(), t.id().to_owned(), c.id().to_owned()];
        let mut content =
            InputRichMessageMediaContent::Video(InputMediaVideo::new(m).thumbnail(t).cover(c));
        assert_eq!(content.files().map(|f| f.id().to_owned()).collect::<Vec<_>>(), expected);
        *content.files_mut().nth(1).unwrap() = InputFile::file_id("changed".into());
        let after: Vec<_> = content.files().map(|f| f.id().to_owned()).collect();
        assert_eq!(after[0], expected[0]);
        assert_ne!(after[1], expected[1]);
        assert_eq!(after[2], expected[2]);

        let voice_file = InputFile::memory(vec![4_u8]).file_name("v");
        let expected = vec![voice_file.id().to_owned()];
        let voice = InputRichMessageMediaContent::VoiceNote(InputMediaVoiceNote::new(voice_file));
        assert_eq!(voice.files().map(|f| f.id().to_owned()).collect::<Vec<_>>(), expected);
    }
}
