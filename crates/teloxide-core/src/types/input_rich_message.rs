use crate::types::{
    InputFile, InputFileLike, InputMediaAnimation, InputMediaAudio, InputMediaDocument,
    InputMediaPhoto, InputMediaVideo, Location, MessageEntity, ParseMode, RichBlockCaption,
    RichBlockTableCell, RichMessageButton, RichText,
};
use serde::{de, Deserialize, Deserializer, Serialize};

use super::unique_json_value::UniqueJsonValue;

// A single spelling table drives both wire directions. Select the payload
// before deserializing it: an internally tagged serde derive would buffer
// fractional numbers in the map representation under arbitrary_precision.
macro_rules! rich_tagged_input {
    ($(#[$meta:meta])* pub enum $name:ident {
        $($(#[$attr:meta])* $variant:ident($payload:ty) => $tag:literal),+ $(,)?
    }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Serialize)]
        #[cfg_attr(test, derive(schemars::JsonSchema))]
        #[serde(tag = "type")]
        pub enum $name {
            $($(#[$attr])* #[serde(rename = $tag)] $variant($payload)),+
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let UniqueJsonValue(mut value) = UniqueJsonValue::deserialize(deserializer)?;
                let tag = value
                    .as_object_mut()
                    .ok_or_else(|| de::Error::custom(concat!("expected an object for ", stringify!($name))))?
                    .remove("type")
                    .ok_or_else(|| de::Error::missing_field("type"))?;
                let tag = tag.as_str().ok_or_else(|| de::Error::custom("type must be a string"))?;
                match tag {
                    $($tag => serde_json::from_value(value)
                        .map(Self::$variant).map_err(de::Error::custom)),+,
                    other => Err(de::Error::unknown_variant(other, &[$($tag),+])),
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

impl<'de> Deserialize<'de> for InputRichMessage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Wire {
            blocks: Option<Vec<InputRichBlock>>,
            html: Option<String>,
            markdown: Option<String>,
            media: Option<Vec<InputRichMessageMedia>>,
            is_rtl: Option<bool>,
            skip_entity_detection: Option<bool>,
        }

        struct WireMap;
        impl<'de> de::Visitor<'de> for WireMap {
            type Value = Wire;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a rich message object")
            }

            fn visit_map<A: de::MapAccess<'de>>(self, map: A) -> Result<Wire, A::Error> {
                Wire::deserialize(de::value::MapAccessDeserializer::new(map))
            }
        }

        let wire = deserializer.deserialize_map(WireMap)?;
        let mut message = match (wire.blocks, wire.html, wire.markdown) {
            (Some(blocks), None, None) => Self::blocks(blocks),
            (None, Some(html), None) => Self::html(html),
            (None, None, Some(markdown)) => Self::markdown(markdown),
            _ => {
                return Err(de::Error::custom("expected exactly one of blocks, html, or markdown"))
            }
        };
        message.media = wire.media;
        message.is_rtl = wire.is_rtl;
        message.skip_entity_detection = wire.skip_entity_detection;
        Ok(message)
    }
}

impl InputFileLike for InputRichMessage {
    fn copy_into(&self, into: &mut dyn FnMut(InputFile)) {
        self.files().for_each(|file| file.copy_into(into));
        self.blocks.copy_into(into);
    }

    fn move_into(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.files_mut().for_each(|file| file.move_into(into));
        self.blocks.move_into(into);
    }
}

/// A media element embedded in an outgoing rich message.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichMessageMedia {
    /// Identifier used by a `tg://photo`, `tg://video`, `tg://audio`, or
    /// `tg://document` link.
    pub id: String,
    /// The referenced media.
    pub media: InputRichMessageMediaContent,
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
    pub enum InputRichMessageMediaContent {
        Animation(InputMediaAnimation) => "animation",
        Audio(InputMediaAudio) => "audio",
        Document(InputMediaDocument) => "document",
        Photo(InputMediaPhoto) => "photo",
        Video(InputMediaVideo) => "video",
        VoiceNote(InputMediaVoiceNote) => "voice_note",
    }
}

impl InputRichMessageMediaContent {
    fn files(&self) -> impl Iterator<Item = &InputFile> {
        let mut files = Vec::new();
        match self {
            Self::Photo(media) => files.push(&media.media),
            Self::Audio(media) => {
                files.push(&media.media);
                files.extend(media.thumbnail.iter());
            }
            Self::Document(media) => {
                files.push(&media.media);
                files.extend(media.thumbnail.iter());
            }
            Self::Animation(media) => {
                files.push(&media.media);
                files.extend(media.thumbnail.iter());
            }
            Self::Video(media) => {
                files.push(&media.media);
                files.extend(media.thumbnail.iter());
                files.extend(media.cover.iter());
            }
            Self::VoiceNote(media) => files.push(&media.media),
        }
        files.into_iter()
    }

    fn files_mut(&mut self) -> impl Iterator<Item = &mut InputFile> {
        let mut files = Vec::new();
        match self {
            Self::Photo(media) => files.push(&mut media.media),
            Self::Audio(media) => {
                files.push(&mut media.media);
                files.extend(media.thumbnail.iter_mut());
            }
            Self::Document(media) => {
                files.push(&mut media.media);
                files.extend(media.thumbnail.iter_mut());
            }
            Self::Animation(media) => {
                files.push(&mut media.media);
                files.extend(media.thumbnail.iter_mut());
            }
            Self::Video(media) => {
                files.push(&mut media.media);
                files.extend(media.thumbnail.iter_mut());
                files.extend(media.cover.iter_mut());
            }
            Self::VoiceNote(media) => files.push(&mut media.media),
        }
        files.into_iter()
    }
}

/// A voice-note media element used in a rich message.
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputMediaVoiceNote {
    #[serde(deserialize_with = "super::input_file::deserialize_file_reference")]
    pub media: InputFile,
    pub caption: Option<String>,
    pub parse_mode: Option<ParseMode>,
    pub caption_entities: Option<Vec<MessageEntity>>,
    pub duration: Option<u16>,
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

    pub const fn duration(mut self, duration: u16) -> Self {
        self.duration = Some(duration);
        self
    }
}

impl InputFileLike for InputMediaVoiceNote {
    fn copy_into(&self, into: &mut dyn FnMut(InputFile)) {
        self.media.copy_into(into);
    }

    fn move_into(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.media.move_into(into);
    }
}

rich_tagged_input! {
    /// A block in an outgoing rich message.
    pub enum InputRichBlock {
        Paragraph(InputRichBlockParagraph) => "paragraph",
        Heading(InputRichBlockSectionHeading) => "heading",
        Pre(InputRichBlockPreformatted) => "pre",
        Footer(InputRichBlockFooter) => "footer",
        Divider(InputRichBlockDivider) => "divider",
        MathematicalExpression(InputRichBlockMathematicalExpression) => "mathematical_expression",
        Anchor(InputRichBlockAnchor) => "anchor",
        List(InputRichBlockList) => "list",
        Blockquote(InputRichBlockBlockQuotation) => "blockquote",
        ExpandableBlockquote(InputRichBlockExpandableBlockQuotation) => "expandable_blockquote",
        Pullquote(InputRichBlockPullQuotation) => "pullquote",
        Collage(InputRichBlockCollage) => "collage",
        Slideshow(InputRichBlockSlideshow) => "slideshow",
        Table(InputRichBlockTable) => "table",
        Buttons(InputRichBlockButtons) => "buttons",
        Document(InputRichBlockDocument) => "document",
        Details(InputRichBlockDetails) => "details",
        Map(InputRichBlockMap) => "map",
        Animation(InputRichBlockAnimation) => "animation",
        Audio(InputRichBlockAudio) => "audio",
        Photo(InputRichBlockPhoto) => "photo",
        Video(InputRichBlockVideo) => "video",
        VoiceNote(InputRichBlockVoiceNote) => "voice_note",
        /// Only valid when sending a rich message draft.
        Thinking(InputRichBlockThinking) => "thinking",
    }
}

impl InputFileLike for InputRichBlock {
    fn copy_into(&self, into: &mut dyn FnMut(InputFile)) {
        match self {
            Self::List(value) => value.items.copy_into(into),
            Self::Blockquote(value) => value.blocks.copy_into(into),
            Self::ExpandableBlockquote(value) => value.blocks.copy_into(into),
            Self::Collage(value) => value.blocks.copy_into(into),
            Self::Slideshow(value) => value.blocks.copy_into(into),
            Self::Details(value) => value.blocks.copy_into(into),
            Self::Buttons(_) => {}
            Self::Document(value) => value.document.copy_into(into),
            Self::Animation(value) => value.animation.copy_into(into),
            Self::Audio(value) => value.audio.copy_into(into),
            Self::Photo(value) => value.photo.copy_into(into),
            Self::Video(value) => value.video.copy_into(into),
            Self::VoiceNote(value) => value.voice_note.copy_into(into),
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
            | Self::Thinking(_) => {}
        }
    }

    fn move_into(&mut self, into: &mut dyn FnMut(InputFile)) {
        match self {
            Self::List(value) => value.items.move_into(into),
            Self::Blockquote(value) => value.blocks.move_into(into),
            Self::ExpandableBlockquote(value) => value.blocks.move_into(into),
            Self::Collage(value) => value.blocks.move_into(into),
            Self::Slideshow(value) => value.blocks.move_into(into),
            Self::Details(value) => value.blocks.move_into(into),
            Self::Buttons(_) => {}
            Self::Document(value) => value.document.move_into(into),
            Self::Animation(value) => value.animation.move_into(into),
            Self::Audio(value) => value.audio.move_into(into),
            Self::Photo(value) => value.photo.move_into(into),
            Self::Video(value) => value.video.move_into(into),
            Self::VoiceNote(value) => value.voice_note.move_into(into),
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
            | Self::Thinking(_) => {}
        }
    }
}

macro_rules! input_rich_text_block {
    ($($type:ident),+ $(,)?) => {
        $(
            #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
            #[cfg_attr(test, derive(schemars::JsonSchema))]
            pub struct $type {
                pub text: RichText,
            }
        )+
    };
}

input_rich_text_block!(InputRichBlockParagraph, InputRichBlockFooter);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichBlockSectionHeading {
    pub text: RichText,
    pub size: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichBlockPreformatted {
    pub text: RichText,
    pub language: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichBlockDivider {}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichBlockMathematicalExpression {
    pub expression: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichBlockAnchor {
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichBlockList {
    pub items: Vec<InputRichBlockListItem>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichBlockListItem {
    pub blocks: Vec<InputRichBlock>,
    pub has_checkbox: Option<bool>,
    pub is_checked: Option<bool>,
    pub value: Option<i64>,
    #[serde(rename = "type")]
    pub type_field: Option<String>,
}

impl InputFileLike for InputRichBlockListItem {
    fn copy_into(&self, into: &mut dyn FnMut(InputFile)) {
        self.blocks.copy_into(into);
    }

    fn move_into(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.blocks.move_into(into);
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde_with::skip_serializing_none]
pub struct InputRichBlockBlockQuotation {
    pub blocks: Vec<InputRichBlock>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credit: Option<RichText>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde_with::skip_serializing_none]
pub struct InputRichBlockExpandableBlockQuotation {
    pub blocks: Vec<InputRichBlock>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credit: Option<RichText>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde_with::skip_serializing_none]
pub struct InputRichBlockPullQuotation {
    pub text: RichText,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credit: Option<RichText>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichBlockCollage {
    pub blocks: Vec<InputRichBlock>,
    pub caption: Option<RichBlockCaption>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichBlockSlideshow {
    pub blocks: Vec<InputRichBlock>,
    pub caption: Option<RichBlockCaption>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichBlockTable {
    pub cells: Vec<Vec<RichBlockTableCell>>,
    pub is_bordered: Option<bool>,
    pub is_striped: Option<bool>,
    pub is_compact: Option<bool>,
    pub caption: Option<RichText>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichBlockButtons {
    pub buttons: Vec<RichMessageButton>,
    pub align: Option<String>,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichBlockDocument {
    pub document: InputMediaDocument,
    pub caption: Option<RichBlockCaption>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichBlockDetails {
    pub summary: RichText,
    pub blocks: Vec<InputRichBlock>,
    pub is_open: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichBlockMap {
    pub location: Location,
    pub zoom: u8,
    pub width: u32,
    pub height: u32,
    pub caption: Option<RichBlockCaption>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichBlockAnimation {
    pub animation: InputMediaAnimation,
    pub caption: Option<RichBlockCaption>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichBlockAudio {
    pub audio: InputMediaAudio,
    pub caption: Option<RichBlockCaption>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichBlockPhoto {
    pub photo: InputMediaPhoto,
    pub caption: Option<RichBlockCaption>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichBlockVideo {
    pub video: InputMediaVideo,
    pub caption: Option<RichBlockCaption>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichBlockVoiceNote {
    pub voice_note: InputMediaVoiceNote,
    pub caption: Option<RichBlockCaption>,
}

/// Only valid in `sendRichMessageDraft`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputRichBlockThinking {
    pub text: RichText,
}

/// Rich message content used by inline, guest, and Web App query results.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
    fn copy_into(&self, into: &mut dyn FnMut(InputFile)) {
        self.rich_message.copy_into(into);
    }

    fn move_into(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.rich_message.move_into(into);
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
            let rich: InputRichMessage = serde_json::from_str(&input.to_string()).unwrap();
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
        let rich: InputRichMessage = serde_json::from_str(wire).unwrap();
        let value = serde_json::to_value(&rich).unwrap();
        let nested = &value["blocks"][0]["blocks"];
        assert_eq!(nested[0]["location"]["latitude"], 12.25);
        assert_eq!(nested[0]["location"]["longitude"], 3.125);
        assert_eq!(nested[1]["video"]["thumbnail"], "thumb-id");
        assert_eq!(nested[1]["video"]["cover"], "https://example.invalid/cover.jpg");
        assert_eq!(serde_json::from_value::<InputRichMessage>(value).unwrap(), rich);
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
            assert!(serde_json::from_str::<InputRichMessage>(wire).is_err(), "{wire}");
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
        let error = serde_json::from_str::<InputRichMessage>(&wire).unwrap_err();
        assert!(error.to_string().contains("attach://"), "{error}");

        for path in ["file:///tmp/sample", "/tmp/sample"] {
            let input = serde_json::json!({
                "blocks": [{"type":"document", "document": {"media": path}}]
            });
            assert!(serde_json::from_value::<InputRichMessage>(input).is_err());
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
        message.copy_into(&mut |file| files.push(file));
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
        rich_message().copy_into(&mut |file| copied.push(file));
        assert_eq!(copied.len(), 3, "copy_into must descend into expandable quotes");

        let mut message = rich_message();
        let mut moved = Vec::new();
        message.move_into(&mut |file| moved.push(file));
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
        message.copy_into(&mut |file| files.push(file));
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
}
