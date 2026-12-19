use reqwest::Url;
use serde::{de, Deserialize, Deserializer, Serialize};
use serde_json::{value::RawValue, Value};

use crate::types::{
    InputFile, InputFileLike, InputRichMessage, InputRichMessageContent, LabeledPrice,
    LinkPreviewOptions, LivePeriod, MessageEntity, ParseMode,
};

/// This object represents the content of a message to be sent as a result of an
/// inline query.
///
/// [The official docs](https://core.telegram.org/bots/api#inputmessagecontent).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum InputMessageContent {
    Text(InputMessageContentText),
    Location(InputMessageContentLocation),
    Venue(InputMessageContentVenue),
    Contact(InputMessageContentContact),
    Invoice(InputMessageContentInvoice),
    Widget(crate::types::InputWidgetMessageContent),
    SharedWidget(crate::types::InputSharedWidgetMessageContent),
    Rich(InputRichMessageContent),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum LegacyInputMessageContent {
    Text(Box<InputMessageContentText>),
    Location(InputMessageContentLocation),
    Venue(Box<InputMessageContentVenue>),
    Contact(Box<InputMessageContentContact>),
    Invoice(Box<InputMessageContentInvoice>),
}

impl From<LegacyInputMessageContent> for InputMessageContent {
    fn from(value: LegacyInputMessageContent) -> Self {
        match value {
            LegacyInputMessageContent::Text(value) => Self::Text(*value),
            LegacyInputMessageContent::Location(value) => Self::Location(value),
            LegacyInputMessageContent::Venue(value) => Self::Venue(*value),
            LegacyInputMessageContent::Contact(value) => Self::Contact(*value),
            LegacyInputMessageContent::Invoice(value) => Self::Invoice(*value),
        }
    }
}

// The Rich wire voice-note DTO is internal to the generated module.
// Both inline reference lists and blocks use the same typed buffered form.
#[derive(Deserialize)]
struct BufferedVoiceNote {
    media: super::input_media::WireFileReference,
    caption: Option<String>,
    parse_mode: Option<ParseMode>,
    caption_entities: Option<Vec<MessageEntity>>,
    duration: Option<u32>,
}

impl From<BufferedVoiceNote> for crate::types::InputMediaVoiceNote {
    fn from(item: BufferedVoiceNote) -> Self {
        Self {
            media: item.media.into(),
            caption: item.caption,
            parse_mode: item.parse_mode,
            caption_entities: item.caption_entities,
            duration: item.duration,
        }
    }
}

fn media_from_inline_value(
    value: serde_json::Value,
) -> serde_json::Result<Vec<crate::types::InputRichMessageMedia>> {
    use crate::types::{InputRichMessageMedia, InputRichMessageMediaContent};

    // These six DTOs have only integral numeric leaves. Unlike Rich
    // blocks, they need neither raw floating-point token provenance nor
    // a generic arbitrary-precision number reconstruction.
    #[derive(Deserialize)]
    struct Media {
        id: String,
        media: MediaKind,
    }

    #[derive(Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum MediaKind {
        Animation(super::input_media::WireInputMediaAnimation),
        Audio(super::input_media::WireInputMediaAudio),
        Document(super::input_media::WireInputMediaDocument),
        Photo(super::input_media::WireInputMediaPhoto),
        Video(super::input_media::WireInputMediaVideo),
        VoiceNote(BufferedVoiceNote),
    }

    serde_json::from_value::<Vec<Media>>(value).map(|media| {
        media
            .into_iter()
            .map(|item| {
                use InputRichMessageMediaContent as Output;
                let media = match item.media {
                    MediaKind::Animation(x) => Output::Animation(x.into()),
                    MediaKind::Audio(x) => Output::Audio(x.into()),
                    MediaKind::Document(x) => Output::Document(x.into()),
                    MediaKind::Photo(x) => Output::Photo(x.into()),
                    MediaKind::Video(x) => Output::Video(x.into()),
                    MediaKind::VoiceNote(x) => Output::VoiceNote(x.into()),
                };
                InputRichMessageMedia::new(item.id, media)
            })
            .collect()
    })
}

fn blocks_from_inline_value(value: Value) -> serde_json::Result<Vec<crate::types::InputRichBlock>> {
    use super::input_media::{
        WireInputMediaAnimation, WireInputMediaAudio, WireInputMediaDocument, WireInputMediaPhoto,
        WireInputMediaVideo,
    };
    use crate::types::{
        InputRichBlock, InputRichBlockAnchor, InputRichBlockAnimation, InputRichBlockAudio,
        InputRichBlockBlockQuotation, InputRichBlockButtons, InputRichBlockCollage,
        InputRichBlockDetails, InputRichBlockDivider, InputRichBlockDocument,
        InputRichBlockExpandableBlockQuotation, InputRichBlockFooter, InputRichBlockList,
        InputRichBlockListItem, InputRichBlockMap, InputRichBlockMathematicalExpression,
        InputRichBlockParagraph, InputRichBlockPhoto, InputRichBlockPreformatted,
        InputRichBlockPullQuotation, InputRichBlockSectionHeading, InputRichBlockSlideshow,
        InputRichBlockTable, InputRichBlockVideo, InputRichBlockVoiceNote, Location,
        RichBlockCaption, RichBlockTableCell, RichMessageButton, RichText,
    };

    // Only known text leaves enter this replay. Their typed fields may
    // contain integers, never float coordinates or unknown text extensions.
    fn supported(value: &Value) -> bool {
        match value {
            Value::String(_) => true,
            Value::Array(values) => values.iter().all(supported),
            Value::Object(object) => match object.get("type").and_then(Value::as_str) {
                Some(
                    "bold" | "italic" | "underline" | "strikethrough" | "spoiler" | "subscript"
                    | "superscript" | "marked" | "code" | "url" | "email_address" | "phone_number"
                    | "bank_card_number" | "ton_address" | "mention" | "hashtag" | "cashtag"
                    | "bot_command" | "anchor_link" | "reference" | "reference_link" | "date_time"
                    | "text_mention",
                ) => object.get("text").is_some_and(supported),
                Some("custom_emoji" | "mathematical_expression" | "anchor") => true,
                Some("button") => object.get("button").is_some_and(supported_button_text),
                _ => false,
            },
            _ => false,
        }
    }

    fn supported_button_text(value: &Value) -> bool {
        value.get("text").is_some_and(supported)
    }

    struct StyledText(RichText);
    impl<'de> Deserialize<'de> for StyledText {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            // The outer block reader already captured/checked duplicates
            // without arbitrary-precision number reconstruction.
            let value = Value::deserialize(deserializer)?;
            if !supported(&value) {
                return Err(de::Error::custom("unsupported buffered Rich text form"));
            }
            serde_json::from_value(value).map(Self).map_err(de::Error::custom)
        }
    }

    struct BufferedButton(RichMessageButton);
    impl<'de> Deserialize<'de> for BufferedButton {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            let value = Value::deserialize(deserializer)?;
            if !supported_button_text(&value) {
                return Err(de::Error::custom("unsupported buffered Rich button text form"));
            }
            serde_json::from_value(value).map(Self).map_err(de::Error::custom)
        }
    }

    #[derive(Deserialize)]
    struct Caption {
        text: StyledText,
        credit: Option<StyledText>,
    }

    impl From<Caption> for RichBlockCaption {
        fn from(value: Caption) -> Self {
            Self { text: value.text.0, credit: value.credit.map(|text| text.0) }
        }
    }

    #[derive(Deserialize)]
    struct ListItem {
        blocks: Vec<Block>,
        has_checkbox: Option<bool>,
        is_checked: Option<bool>,
        value: Option<i64>,
        #[serde(rename = "type")]
        type_field: Option<String>,
    }

    #[derive(Deserialize)]
    struct TableCell {
        text: Option<StyledText>,
        is_header: Option<bool>,
        colspan: Option<u32>,
        rowspan: Option<u32>,
        align: String,
        valign: String,
    }

    impl From<TableCell> for RichBlockTableCell {
        fn from(cell: TableCell) -> Self {
            Self {
                text: cell.text.map(|text| text.0),
                is_header: cell.is_header,
                colspan: cell.colspan,
                rowspan: cell.rowspan,
                align: cell.align,
                valign: cell.valign,
            }
        }
    }

    #[derive(Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum Block {
        Paragraph {
            text: StyledText,
        },
        Footer {
            text: StyledText,
        },
        Heading {
            text: StyledText,
            size: u8,
        },
        Pre {
            text: StyledText,
            language: Option<String>,
        },
        Blockquote {
            blocks: Vec<Block>,
            credit: Option<StyledText>,
        },
        ExpandableBlockquote {
            blocks: Vec<Block>,
            credit: Option<StyledText>,
        },
        Pullquote {
            text: StyledText,
            credit: Option<StyledText>,
        },
        Details {
            summary: StyledText,
            blocks: Vec<Block>,
            is_open: Option<bool>,
        },
        Collage {
            blocks: Vec<Block>,
            caption: Option<Caption>,
        },
        Slideshow {
            blocks: Vec<Block>,
            caption: Option<Caption>,
        },
        List {
            items: Vec<ListItem>,
        },
        Table {
            cells: Vec<Vec<TableCell>>,
            is_bordered: Option<bool>,
            is_striped: Option<bool>,
            is_compact: Option<bool>,
            caption: Option<StyledText>,
        },
        Buttons {
            buttons: Vec<BufferedButton>,
            align: Option<String>,
        },
        Map {
            location: Location,
            zoom: Option<u8>,
            width: Option<u32>,
            height: Option<u32>,
            caption: Option<Caption>,
        },
        Animation {
            animation: WireInputMediaAnimation,
            caption: Option<Caption>,
        },
        Audio {
            audio: WireInputMediaAudio,
            caption: Option<Caption>,
        },
        Document {
            document: WireInputMediaDocument,
            caption: Option<Caption>,
        },
        Photo {
            photo: WireInputMediaPhoto,
            caption: Option<Caption>,
        },
        Video {
            video: WireInputMediaVideo,
            caption: Option<Caption>,
        },
        VoiceNote {
            voice_note: BufferedVoiceNote,
            caption: Option<Caption>,
        },
        Anchor {
            name: String,
        },
        Divider {},
        MathematicalExpression {
            expression: String,
        },
    }

    fn into_public(block: Block) -> InputRichBlock {
        match block {
            Block::Paragraph { text } => {
                InputRichBlock::Paragraph(InputRichBlockParagraph { text: text.0 })
            }
            Block::Footer { text } => InputRichBlock::Footer(InputRichBlockFooter { text: text.0 }),
            Block::Heading { text, size } => {
                InputRichBlock::Heading(InputRichBlockSectionHeading { text: text.0, size })
            }
            Block::Pre { text, language } => {
                InputRichBlock::Pre(InputRichBlockPreformatted { text: text.0, language })
            }
            Block::Blockquote { blocks, credit } => {
                InputRichBlock::Blockquote(InputRichBlockBlockQuotation {
                    blocks: blocks.into_iter().map(into_public).collect(),
                    credit: credit.map(|text| text.0),
                })
            }
            Block::ExpandableBlockquote { blocks, credit } => {
                InputRichBlock::ExpandableBlockquote(InputRichBlockExpandableBlockQuotation {
                    blocks: blocks.into_iter().map(into_public).collect(),
                    credit: credit.map(|text| text.0),
                })
            }
            Block::Pullquote { text, credit } => {
                InputRichBlock::Pullquote(InputRichBlockPullQuotation {
                    text: text.0,
                    credit: credit.map(|text| text.0),
                })
            }
            Block::Details { summary, blocks, is_open } => {
                InputRichBlock::Details(InputRichBlockDetails {
                    summary: summary.0,
                    blocks: blocks.into_iter().map(into_public).collect(),
                    is_open,
                })
            }
            Block::Collage { blocks, caption } => InputRichBlock::Collage(InputRichBlockCollage {
                blocks: blocks.into_iter().map(into_public).collect(),
                caption: caption.map(Into::into),
            }),
            Block::Slideshow { blocks, caption } => {
                InputRichBlock::Slideshow(InputRichBlockSlideshow {
                    blocks: blocks.into_iter().map(into_public).collect(),
                    caption: caption.map(Into::into),
                })
            }
            Block::List { items } => InputRichBlock::List(InputRichBlockList {
                items: items
                    .into_iter()
                    .map(|item| InputRichBlockListItem {
                        blocks: item.blocks.into_iter().map(into_public).collect(),
                        has_checkbox: item.has_checkbox,
                        is_checked: item.is_checked,
                        value: item.value,
                        type_field: item.type_field,
                    })
                    .collect(),
            }),
            Block::Table { cells, is_bordered, is_striped, is_compact, caption } => {
                InputRichBlock::Table(InputRichBlockTable {
                    cells: cells
                        .into_iter()
                        .map(|row| row.into_iter().map(Into::into).collect())
                        .collect(),
                    is_bordered,
                    is_striped,
                    is_compact,
                    caption: caption.map(|text| text.0),
                })
            }
            Block::Buttons { buttons, align } => InputRichBlock::Buttons(InputRichBlockButtons {
                buttons: buttons.into_iter().map(|button| button.0).collect(),
                align,
            }),
            Block::Animation { animation, caption } => {
                InputRichBlock::Animation(InputRichBlockAnimation {
                    animation: animation.into(),
                    caption: caption.map(Into::into),
                })
            }
            Block::Audio { audio, caption } => InputRichBlock::Audio(InputRichBlockAudio {
                audio: audio.into(),
                caption: caption.map(Into::into),
            }),
            Block::Document { document, caption } => {
                InputRichBlock::Document(InputRichBlockDocument {
                    document: document.into(),
                    caption: caption.map(Into::into),
                })
            }
            Block::Map { location, zoom, width, height, caption } => {
                InputRichBlock::Map(InputRichBlockMap {
                    location,
                    zoom,
                    width,
                    height,
                    caption: caption.map(Into::into),
                })
            }
            Block::Photo { photo, caption } => InputRichBlock::Photo(InputRichBlockPhoto {
                photo: photo.into(),
                caption: caption.map(Into::into),
            }),
            Block::Video { video, caption } => InputRichBlock::Video(InputRichBlockVideo {
                video: video.into(),
                caption: caption.map(Into::into),
            }),
            Block::VoiceNote { voice_note, caption } => {
                InputRichBlock::VoiceNote(InputRichBlockVoiceNote {
                    voice_note: voice_note.into(),
                    caption: caption.map(Into::into),
                })
            }
            Block::Anchor { name } => InputRichBlock::Anchor(InputRichBlockAnchor { name }),
            Block::Divider {} => InputRichBlock::Divider(InputRichBlockDivider::default()),
            Block::MathematicalExpression { expression } => {
                InputRichBlock::MathematicalExpression(InputRichBlockMathematicalExpression {
                    expression,
                })
            }
        }
    }

    serde_json::from_value::<Vec<Block>>(value)
        .map(|blocks| blocks.into_iter().map(into_public).collect())
}

impl<'de> Deserialize<'de> for InputMessageContent {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        Self::decode_with_mode(
            deserializer,
            super::inline_query_result::is_buffered_inline_result(),
        )
    }
}

impl InputMessageContent {
    fn decode_with_mode<'de, D>(deserializer: D, buffered_inline: bool) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        // Tagged Serde replay cannot recover original JSON tokens. A
        // text-source Rich message does not need numeric token provenance.
        #[derive(Deserialize)]
        struct RichTextSource {
            html: Option<String>,
            markdown: Option<String>,
            is_rtl: Option<bool>,
            skip_entity_detection: Option<bool>,
            blocks: Option<super::unique_json_value::UniqueBinaryJsonValue>,
            media: Option<super::unique_json_value::UniqueBinaryJsonValue>,
        }

        struct ContentVisitor {
            human_readable: bool,
            buffered_inline: bool,
        }

        enum RichInput {
            Raw(Box<RawValue>),
            Binary(Value),
            Text(RichTextSource),
        }

        impl<'de> de::Visitor<'de> for ContentVisitor {
            type Value = InputMessageContent;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("an input message content object")
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: de::MapAccess<'de>,
            {
                use super::{unique_json_value::UniqueBinaryJsonValue, wire_decode::Key};

                let mut fields = serde_json::Map::new();
                let mut rich = None;
                while let Some(key) = map.next_key::<Key<'de>>()? {
                    if key.as_str() != "rich_message" {
                        // The existing seven forms still use the same Value
                        // and legacy decoder; only Rich requires raw capture.
                        match fields.entry(key.into_owned()) {
                            serde_json::map::Entry::Vacant(slot) => {
                                slot.insert(map.next_value()?);
                            }
                            serde_json::map::Entry::Occupied(slot) => {
                                return Err(de::Error::custom(format_args!(
                                    "duplicate field `{}`",
                                    slot.key()
                                )));
                            }
                        }
                        continue;
                    }
                    if rich.is_some() {
                        return Err(de::Error::duplicate_field("rich_message"));
                    }
                    rich = Some(if self.buffered_inline && self.human_readable {
                        RichInput::Text(map.next_value()?)
                    } else if self.human_readable {
                        RichInput::Raw(map.next_value()?)
                    } else {
                        let UniqueBinaryJsonValue(value) = map.next_value()?;
                        RichInput::Binary(value)
                    });
                }

                let Some(rich) = rich else {
                    return InputMessageContent::decode_existing(Value::Object(fields));
                };

                let has = |key| fields.contains_key(key);
                let shapes = [
                    has("message_text"),
                    has("latitude") || has("longitude"),
                    has("address"),
                    has("phone_number") || has("first_name"),
                    ["prices", "payload", "currency", "provider_token"].into_iter().any(has),
                    has("html"),
                    has("widget_id"),
                    true,
                ];
                if super::message_policy::select_input_content_shape(&shapes) != 8 {
                    return Err(de::Error::custom("input message content has conflicting shapes"));
                }
                match rich {
                    RichInput::Raw(raw) => InputRichMessage::from_wire(raw.get()),
                    RichInput::Binary(value) => InputRichMessage::from_buffered_value(value),
                    RichInput::Text(source) => {
                        let mut message = match (source.blocks, source.html, source.markdown) {
                            (Some(blocks), None, None) => InputRichMessage::blocks(
                                blocks_from_inline_value(blocks.0).map_err(de::Error::custom)?,
                            ),
                            (None, Some(html), None) => InputRichMessage::html(html),
                            (None, None, Some(markdown)) => InputRichMessage::markdown(markdown),
                            _ => {
                                return Err(de::Error::custom(
                                    "expected exactly one of blocks, html, or markdown",
                                ));
                            }
                        };
                        message.media = source
                            .media
                            .map(|media| media_from_inline_value(media.0))
                            .transpose()
                            .map_err(de::Error::custom)?;
                        message.is_rtl = source.is_rtl;
                        message.skip_entity_detection = source.skip_entity_detection;
                        Ok(message)
                    }
                }
                .map(InputRichMessageContent::new)
                .map(InputMessageContent::Rich)
                .map_err(de::Error::custom)
            }
        }

        let human_readable = deserializer.is_human_readable();
        deserializer.deserialize_any(ContentVisitor { human_readable, buffered_inline })
    }
}

impl InputMessageContent {
    fn decode_existing<E>(value: Value) -> Result<Self, E>
    where
        E: de::Error,
    {
        // Eight-shape exclusivity on the legacy path too (audit
        // B1-D07): the rich branch above already enforces it via the
        // shared selector; without this, untagged decoding silently
        // picks the first matching legacy shape and ignores the rest.
        // `rich_message` cannot occur here (handled by the caller).
        let has = |key: &str| value.get(key).is_some();
        let coordinates = has("latitude") || has("longitude");
        // Coordinates with Venue-only Foursquare or Google metadata cannot
        // fall back to Location: that would silently discard the metadata.
        // Leave the required title and address checks to the Venue DTO.
        let venue = has("address")
            || (coordinates
                && ["foursquare_id", "foursquare_type", "google_place_id", "google_place_type"]
                    .into_iter()
                    .any(has));
        let shapes = [
            has("message_text"),
            coordinates && !venue,
            venue,
            has("phone_number") || has("first_name"),
            ["prices", "payload", "currency", "provider_token"].into_iter().any(has),
            has("html"),
            has("widget_id"),
            false,
        ];
        let selected = super::message_policy::select_input_content_shape(&shapes);
        if selected == super::message_policy::CONFLICTING_DISCRIMINATORS {
            return Err(E::custom("input message content has conflicting shapes"));
        }
        // Dispatch explicitly by the selected shape: untagged fallback
        // would re-introduce first-match-wins for complete shapes
        // (e.g. an incomplete Venue payload decoding as Location and
        // silently dropping `address`). No discriminator falls through
        // to the legacy untagged decoder for its error.
        match selected {
            1 => serde_json::from_value::<InputMessageContentText>(value)
                .map(Self::Text)
                .map_err(E::custom),
            2 => serde_json::from_value::<InputMessageContentLocation>(value)
                .map(Self::Location)
                .map_err(E::custom),
            3 => serde_json::from_value::<InputMessageContentVenue>(value)
                .map(Self::Venue)
                .map_err(E::custom),
            4 => serde_json::from_value::<InputMessageContentContact>(value)
                .map(Self::Contact)
                .map_err(E::custom),
            5 => serde_json::from_value::<InputMessageContentInvoice>(value)
                .map(Self::Invoice)
                .map_err(E::custom),
            6 => serde_json::from_value(value).map(Self::Widget).map_err(E::custom),
            7 => serde_json::from_value(value).map(Self::SharedWidget).map_err(E::custom),
            _ => serde_json::from_value::<LegacyInputMessageContent>(value)
                .map(Into::into)
                .map_err(E::custom),
        }
    }
}

impl InputFileLike for InputMessageContent {
    fn copy_into(&self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.visit_file_refs(&mut |file| file.copy_into(only_attachments, into));
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.visit_files_mut(&mut |file| file.move_into(only_attachments, into));
    }

    fn visit_file_refs<'a>(&'a self, visit: &mut dyn FnMut(&'a InputFile)) -> bool {
        match self {
            Self::Rich(value) => value.visit_file_refs(visit),
            Self::Text(_)
            | Self::Location(_)
            | Self::Venue(_)
            | Self::Contact(_)
            | Self::Invoice(_)
            | Self::Widget(_)
            | Self::SharedWidget(_) => true,
        }
    }

    fn visit_files_mut(&mut self, visit: &mut dyn FnMut(&mut InputFile)) {
        if let Self::Rich(value) = self {
            value.visit_files_mut(visit);
        }
    }
}
/// Represents the content of a text message to be sent as the result of an
/// inline query.
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputMessageContentText {
    /// Text of the message to be sent, 1-4096 characters.
    pub message_text: String,

    /// Send [Markdown] or [HTML], if you want Telegram apps to show [bold,
    /// italic, fixed-width text or inline URLs] in the media caption.
    ///
    /// [Markdown]: https://core.telegram.org/bots/api#markdown-style
    /// [HTML]: https://core.telegram.org/bots/api#html-style
    /// [bold, italic, fixed-width text or inline URLs]: https://core.telegram.org/bots/api#formatting-options
    pub parse_mode: Option<ParseMode>,

    /// List of special entities that appear in message text, which can be
    /// specified instead of `parse_mode`.
    pub entities: Option<Vec<MessageEntity>>,

    /// Link preview generation options for the message
    pub link_preview_options: Option<LinkPreviewOptions>,
}

impl InputMessageContentText {
    pub fn new<S>(message_text: S) -> Self
    where
        S: Into<String>,
    {
        Self {
            message_text: message_text.into(),
            parse_mode: None,
            entities: None,
            link_preview_options: None,
        }
    }

    pub fn message_text<S>(mut self, val: S) -> Self
    where
        S: Into<String>,
    {
        self.message_text = val.into();
        self
    }

    #[must_use]
    pub fn parse_mode(mut self, val: ParseMode) -> Self {
        self.parse_mode = Some(val);
        self
    }

    pub fn entities<C>(mut self, val: C) -> Self
    where
        C: IntoIterator<Item = MessageEntity>,
    {
        self.entities = Some(val.into_iter().collect());
        self
    }

    #[must_use]
    pub fn link_preview_options(mut self, val: LinkPreviewOptions) -> Self {
        self.link_preview_options = Some(val);
        self
    }
}

/// Represents the content of a location message to be sent as the result of an
/// inline query.
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputMessageContentLocation {
    /// Latitude of the location in degrees.
    pub latitude: f64,

    /// Longitude of the location in degrees.
    pub longitude: f64,

    /// The radius of uncertainty for the location, measured in meters; 0-1500
    pub horizontal_accuracy: Option<f64>,

    /// Period in seconds for which the location can be updated, should be
    /// between 60 and 86400, or 0x7FFFFFFF for live locations that can be
    /// edited indefinitely.
    pub live_period: Option<LivePeriod>,

    /// For live locations, a direction in which the user is moving, in degrees.
    /// Must be between 1 and 360 if specified.
    pub heading: Option<u16>,

    /// For live locations, a maximum distance for proximity alerts about
    /// approaching another chat member, in meters. Must be between 1 and 100000
    /// if specified.
    pub proximity_alert_radius: Option<u32>,
}

impl InputMessageContentLocation {
    #[must_use]
    pub const fn new(latitude: f64, longitude: f64) -> Self {
        Self {
            latitude,
            longitude,
            live_period: None,
            horizontal_accuracy: None,
            heading: None,
            proximity_alert_radius: None,
        }
    }

    #[must_use]
    pub const fn latitude(mut self, val: f64) -> Self {
        self.latitude = val;
        self
    }

    #[must_use]
    pub const fn longitude(mut self, val: f64) -> Self {
        self.longitude = val;
        self
    }

    #[must_use]
    pub const fn live_period(mut self, val: LivePeriod) -> Self {
        self.live_period = Some(val);
        self
    }
}

/// Represents the content of a venue message to be sent as the result of
/// an inline query.
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputMessageContentVenue {
    /// Latitude of the venue in degrees.
    pub latitude: f64,

    /// Longitude of the venue in degrees.
    pub longitude: f64,

    /// Name of the venue.
    pub title: String,

    /// Address of the venue.
    pub address: String,

    /// Foursquare identifier of the venue, if known.
    pub foursquare_id: Option<String>,

    /// Foursquare type of the venue, if known. (For example,
    /// `arts_entertainment/default`, `arts_entertainment/aquarium`
    /// or `food/icecream`.)
    pub foursquare_type: Option<String>,

    /// Google Places identifier of the venue.
    pub google_place_id: Option<String>,

    /// Google Places type of the venue. (See [supported types].)
    ///
    /// [supported types]: https://developers.google.com/places/web-service/supported_types
    pub google_place_type: Option<String>,
}

impl InputMessageContentVenue {
    pub fn new<S1, S2>(latitude: f64, longitude: f64, title: S1, address: S2) -> Self
    where
        S1: Into<String>,
        S2: Into<String>,
    {
        Self {
            latitude,
            longitude,
            title: title.into(),
            address: address.into(),
            foursquare_id: None,
            foursquare_type: None,
            google_place_id: None,
            google_place_type: None,
        }
    }

    #[must_use]
    pub fn latitude(mut self, val: f64) -> Self {
        self.latitude = val;
        self
    }

    #[must_use]
    pub fn longitude(mut self, val: f64) -> Self {
        self.longitude = val;
        self
    }

    pub fn title<S>(mut self, val: S) -> Self
    where
        S: Into<String>,
    {
        self.title = val.into();
        self
    }

    pub fn address<S>(mut self, val: S) -> Self
    where
        S: Into<String>,
    {
        self.address = val.into();
        self
    }

    pub fn foursquare_id<S>(mut self, val: S) -> Self
    where
        S: Into<String>,
    {
        self.foursquare_id = Some(val.into());
        self
    }

    pub fn foursquare_type<S>(mut self, val: S) -> Self
    where
        S: Into<String>,
    {
        self.foursquare_type = Some(val.into());
        self
    }
}

/// Represents the content of a contact message to be sent as the result of
/// an inline query.
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputMessageContentContact {
    /// Contact's phone number.
    pub phone_number: String,

    /// Contact's first name.
    pub first_name: String,

    /// Contact's last name.
    pub last_name: Option<String>,

    /// Additional data about the contact in the form of a [vCard], 0-2048
    /// bytes.
    ///
    /// [vCard]: https://en.wikipedia.org/wiki/VCard
    pub vcard: Option<String>,
}

impl InputMessageContentContact {
    pub fn new<S1, S2>(phone_number: S1, first_name: S2) -> Self
    where
        S1: Into<String>,
        S2: Into<String>,
    {
        Self {
            phone_number: phone_number.into(),
            first_name: first_name.into(),
            last_name: None,
            vcard: None,
        }
    }

    pub fn phone_number<S>(mut self, val: S) -> Self
    where
        S: Into<String>,
    {
        self.phone_number = val.into();
        self
    }

    pub fn first_name<S>(mut self, val: S) -> Self
    where
        S: Into<String>,
    {
        self.first_name = val.into();
        self
    }

    pub fn last_name<S>(mut self, val: S) -> Self
    where
        S: Into<String>,
    {
        self.last_name = Some(val.into());
        self
    }

    pub fn vcard<S>(mut self, val: S) -> Self
    where
        S: Into<String>,
    {
        self.vcard = Some(val.into());
        self
    }
}

/// Represents the [content] of an invoice message to be sent as the result of
/// an inline query.
///
/// [content]: InputMessageContent
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputMessageContentInvoice {
    /// Product name, 1-32 characters
    pub title: String,

    /// Product description, 1-255 characters
    pub description: String,

    /// Bot-defined invoice payload, 1-128 bytes. This will not be displayed to
    /// the user, use for your internal processes.
    pub payload: String,

    /// Payment provider token, obtained via [@Botfather].
    /// Pass `None` for payments in [Telegram Stars].
    ///
    /// [@Botfather]: https://t.me/Botfather
    /// [Telegram Stars]: https://t.me/BotNews/90
    pub provider_token: Option<String>,

    /// Three-letter ISO 4217 currency code, see [more on currencies]. Pass
    /// `XTR` for payments in [Telegram Stars].
    ///
    /// [more on currencies]: https://core.telegram.org/bots/payments#supported-currencies
    /// [Telegram Stars]: https://t.me/BotNews/90
    pub currency: String,

    /// Price breakdown, list of components (e.g. product price, tax, discount,
    /// delivery cost, delivery tax, bonus, etc.)
    pub prices: Vec<LabeledPrice>,

    /// ----The maximum accepted amount for tips in the smallest units of the
    /// currency (integer, not float/double). For example, for a maximum tip of
    /// US$ 1.45 pass max_tip_amount = 145. See the exp parameter in
    /// currencies.json, it shows the number of digits past the decimal point
    /// for each currency (2 for the majority of currencies). Defaults to 0.
    /// Not supported for payments in Telegram Stars.
    pub max_tip_amount: Option<u32>,

    /// List of suggested amounts of tip in the smallest units of the currency
    /// (integer, not float/double). At most 4 suggested tip amounts can be
    /// specified. The suggested tip amounts must be positive, passed in a
    /// strictly increased order and must not exceed max_tip_amount.
    pub suggested_tip_amounts: Option<Vec<u32>>,

    /// ----A JSON-serialized object for data about the invoice, which will be
    /// shared with the payment provider. A detailed description of the required
    /// fields should be provided by the payment provider.
    pub provider_data: Option<String>,

    /// URL of the product photo for the invoice. Can be a photo of the goods or
    /// a marketing image for a service. People like it better when they see
    /// what they are paying for.
    pub photo_url: Option<Url>,

    /// Photo size
    pub photo_size: Option<u32>,

    /// Photo width
    pub photo_width: Option<u32>,

    /// Photo height
    pub photo_height: Option<u32>,

    /// Pass `true`, if you require the user's full name to complete the order
    pub need_name: Option<bool>,

    /// Pass `true`, if you require the user's phone number to complete the
    /// order
    pub need_phone_number: Option<bool>,

    /// Pass `true`, if you require the user's email address to complete the
    /// order
    pub need_email: Option<bool>,

    /// Pass `true`, if you require the user's shipping address to complete the
    /// order
    pub need_shipping_address: Option<bool>,

    /// Pass True, if user's phone number should be sent to provider
    pub send_phone_number_to_provider: Option<bool>,

    /// Pass True, if user's email address should be sent to provider
    pub send_email_to_provider: Option<bool>,

    /// Pass True, if the final price depends on the shipping method
    pub is_flexible: Option<bool>,
}

impl InputMessageContentInvoice {
    pub fn new<T, D, PA, PT, C, PR>(
        title: T,
        description: D,
        payload: PA,
        currency: C,
        prices: PR,
    ) -> Self
    where
        T: Into<String>,
        D: Into<String>,
        PA: Into<String>,
        C: Into<String>,
        PR: IntoIterator<Item = LabeledPrice>,
    {
        let title = title.into();
        let description = description.into();
        let payload = payload.into();
        let currency = currency.into();
        let prices = prices.into_iter().collect();

        Self {
            title,
            description,
            payload,
            provider_token: None,
            currency,
            prices,
            max_tip_amount: None,
            suggested_tip_amounts: None,
            provider_data: None,
            photo_url: None,
            photo_size: None,
            photo_width: None,
            photo_height: None,
            need_name: None,
            need_phone_number: None,
            need_email: None,
            need_shipping_address: None,
            send_phone_number_to_provider: None,
            send_email_to_provider: None,
            is_flexible: None,
        }
    }

    pub fn title<T>(mut self, val: T) -> Self
    where
        T: Into<String>,
    {
        self.title = val.into();
        self
    }

    pub fn description<T>(mut self, val: T) -> Self
    where
        T: Into<String>,
    {
        self.description = val.into();
        self
    }

    pub fn payload<T>(mut self, val: T) -> Self
    where
        T: Into<String>,
    {
        self.payload = val.into();
        self
    }

    pub fn provider_token<T>(mut self, val: T) -> Self
    where
        T: Into<String>,
    {
        self.provider_token = Some(val.into());
        self
    }

    #[must_use]
    pub fn currency<T>(mut self, val: T) -> Self
    where
        T: Into<String>,
    {
        self.currency = val.into();
        self
    }

    pub fn prices<T>(mut self, val: T) -> Self
    where
        T: IntoIterator<Item = LabeledPrice>,
    {
        self.prices = val.into_iter().collect();
        self
    }

    #[must_use]
    pub fn max_tip_amount(mut self, val: u32) -> Self {
        self.max_tip_amount = Some(val);
        self
    }

    pub fn suggested_tip_amounts<T>(mut self, val: T) -> Self
    where
        T: IntoIterator<Item = u32>,
    {
        self.suggested_tip_amounts = Some(val.into_iter().collect());
        self
    }

    pub fn provider_data<T>(mut self, val: T) -> Self
    where
        T: Into<String>,
    {
        self.provider_data = Some(val.into());
        self
    }

    #[must_use]
    pub fn photo_url(mut self, val: Url) -> Self {
        self.photo_url = Some(val);
        self
    }

    #[must_use]
    pub fn photo_size(mut self, val: u32) -> Self {
        self.photo_size = Some(val);
        self
    }

    #[must_use]
    pub fn photo_width(mut self, val: u32) -> Self {
        self.photo_width = Some(val);
        self
    }

    #[must_use]
    pub fn photo_height(mut self, val: u32) -> Self {
        self.photo_height = Some(val);
        self
    }

    #[must_use]
    pub fn need_name(mut self, val: bool) -> Self {
        self.need_name = Some(val);
        self
    }

    #[must_use]
    pub fn need_phone_number(mut self, val: bool) -> Self {
        self.need_phone_number = Some(val);
        self
    }

    #[must_use]
    pub fn need_email(mut self, val: bool) -> Self {
        self.need_email = Some(val);
        self
    }

    #[must_use]
    pub fn need_shipping_address(mut self, val: bool) -> Self {
        self.need_shipping_address = Some(val);
        self
    }

    #[must_use]
    pub fn send_phone_number_to_provider(mut self, val: bool) -> Self {
        self.send_phone_number_to_provider = Some(val);
        self
    }

    #[must_use]
    pub fn send_email_to_provider(mut self, val: bool) -> Self {
        self.send_email_to_provider = Some(val);
        self
    }

    #[allow(clippy::wrong_self_convention)]
    #[must_use]
    pub fn is_flexible(mut self, val: bool) -> Self {
        self.is_flexible = Some(val);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{InputMediaPhoto, InputRichBlock, InputRichBlockPhoto, InputRichMessage};

    #[test]
    fn conflicting_legacy_shapes_are_rejected() {
        // Audit B1-D07: the legacy (non-rich) path must enforce the same
        // eight-shape exclusivity as the rich path. Previously untagged
        // order silently picked Text and ignored location fields.
        let conflicts = [
            // text + location
            r#"{"message_text":"hi","latitude":1.0,"longitude":2.0}"#,
            // text + contact
            r#"{"message_text":"hi","phone_number":"+123","first_name":"n"}"#,
            // contact + invoice
            r#"{"phone_number":"+123","prices":[{"label":"x","amount":1}],"payload":"p","currency":"XTR"}"#,
            // text + invoice
            r#"{"message_text":"hi","prices":[{"label":"x","amount":1}],"payload":"p","currency":"XTR"}"#,
        ];
        for payload in conflicts {
            let err = serde_json::from_str::<InputMessageContent>(payload)
                .expect_err(&format!("conflicting payload must fail: {payload}"));
            assert!(
                err.to_string().contains("conflicting shapes"),
                "unexpected error for {payload}: {err}"
            );
        }

        // Single shapes still decode.
        assert!(matches!(
            serde_json::from_str::<InputMessageContent>(r#"{"message_text":"hi"}"#).unwrap(),
            InputMessageContent::Text(_)
        ));
        assert!(matches!(
            serde_json::from_str::<InputMessageContent>(r#"{"latitude":1.0,"longitude":2.0}"#)
                .unwrap(),
            InputMessageContent::Location(_)
        ));
        // Venue is the complete shape: lat/long + address + title must
        // select Venue, not a location/venue "conflict" (B1F review).
        assert!(matches!(
            serde_json::from_str::<InputMessageContent>(
                r#"{"latitude":1.0,"longitude":2.0,"title":"t","address":"a"}"#
            )
            .unwrap(),
            InputMessageContent::Venue(_)
        ));
        // Incomplete Venue (address but no title) must not silently
        // decode as Location dropping the address.
        assert!(serde_json::from_str::<InputMessageContent>(
            r#"{"latitude":1.0,"longitude":2.0,"address":"somewhere"}"#
        )
        .is_err());
        // Address combined with another shape still conflicts.
        let err = serde_json::from_str::<InputMessageContent>(
            r#"{"latitude":1.0,"longitude":2.0,"title":"t","address":"a","message_text":"hi"}"#,
        )
        .expect_err("venue+text must fail");
        assert!(err.to_string().contains("conflicting shapes"), "{err}");
    }

    #[test]
    fn cloned_rich_content_with_upload_is_equal() {
        let content =
            InputMessageContent::Rich(InputRichMessageContent::new(InputRichMessage::blocks([
                InputRichBlock::Photo(InputRichBlockPhoto {
                    photo: InputMediaPhoto::new(InputFile::memory("photo")),
                    caption: None,
                }),
            ])));

        assert_eq!(content, content.clone());
    }

    #[test]
    fn variants_without_uploads_leave_file_visitors_empty() {
        let invoice = serde_json::from_value(serde_json::json!({
            "title": "Title", "description": "Description", "payload": "payload",
            "currency": "XTR", "prices": [{"label": "item", "amount": 1}],
            "photo_url": "https://example.invalid/photo"
        }))
        .unwrap();
        let cases = [
            InputMessageContent::Text(InputMessageContentText::new("text")),
            InputMessageContent::Location(InputMessageContentLocation::new(1.25, 2.5)),
            InputMessageContent::Venue(InputMessageContentVenue::new(
                1.25, 2.5, "title", "address",
            )),
            InputMessageContent::Contact(InputMessageContentContact::new("+123", "name")),
            InputMessageContent::Invoice(invoice),
            InputMessageContent::Widget(crate::types::InputWidgetMessageContent::new(
                "<p>Widget</p>",
            )),
            InputMessageContent::SharedWidget(crate::types::InputSharedWidgetMessageContent::new(
                "id",
            )),
        ];
        for mut content in cases {
            let before = serde_json::to_value(&content).unwrap();
            content.copy_into(false, &mut |_| panic!("unexpected upload while copying"));
            content.move_into(false, &mut |_| panic!("unexpected upload while moving"));
            assert_eq!(serde_json::to_value(&content).unwrap(), before);
        }
    }

    #[test]
    fn rich_file_visitors_match_direct_delegation() {
        let blocks = ["first", "second"].map(|contents| {
            InputRichBlock::Photo(InputRichBlockPhoto {
                photo: InputMediaPhoto::new(InputFile::memory(contents)),
                caption: None,
            })
        });
        let mut direct = InputRichMessageContent::new(InputRichMessage::blocks(blocks));
        let mut wrapped = InputMessageContent::Rich(direct.clone());
        let mut expected = Vec::new();
        let mut actual = Vec::new();
        direct.copy_into(false, &mut |file| expected.push(file));
        wrapped.copy_into(false, &mut |file| actual.push(file));
        assert_eq!(expected.len(), 2);
        assert_eq!(actual, expected);

        expected.clear();
        actual.clear();
        direct.move_into(false, &mut |file| expected.push(file));
        wrapped.move_into(false, &mut |file| actual.push(file));
        assert_eq!(expected.len(), 2);
        assert_eq!(actual, expected);
        assert_eq!(wrapped, InputMessageContent::Rich(direct));
    }

    #[test]
    fn text_serialize() {
        let expected_json =
            r#"{"message_text":"text","link_preview_options":{"is_disabled":true}}"#;
        let text_content = InputMessageContent::Text(InputMessageContentText {
            message_text: String::from("text"),
            parse_mode: None,
            entities: None,
            link_preview_options: Some(LinkPreviewOptions {
                is_disabled: true,
                url: None,
                prefer_small_media: false,
                prefer_large_media: false,
                show_above_text: false,
            }),
        });

        let actual_json = serde_json::to_string(&text_content).unwrap();
        assert_eq!(expected_json, actual_json);
    }

    #[test]
    fn location_serialize() {
        let expected_json = r#"{"latitude":59.08,"longitude":38.4326}"#;
        let location_content = InputMessageContent::Location(InputMessageContentLocation {
            latitude: 59.08,
            longitude: 38.4326,
            live_period: None,
            horizontal_accuracy: None,
            heading: None,
            proximity_alert_radius: None,
        });

        let actual_json = serde_json::to_string(&location_content).unwrap();
        assert_eq!(expected_json, actual_json);
    }

    #[test]
    fn venue_serialize() {
        let expected_json = r#"{"latitude":59.08,"longitude":38.4326,"title":"some title","address":"some address"}"#;
        let venue_content = InputMessageContent::Venue(InputMessageContentVenue {
            latitude: 59.08,
            longitude: 38.4326,
            title: String::from("some title"),
            address: String::from("some address"),
            foursquare_id: None,
            foursquare_type: None,
            google_place_id: None,
            google_place_type: None,
        });

        let actual_json = serde_json::to_string(&venue_content).unwrap();
        assert_eq!(expected_json, actual_json);
    }

    #[test]
    fn contact_serialize() {
        let expected_json = r#"{"phone_number":"+3800000000","first_name":"jhon"}"#;
        let contact_content = InputMessageContent::Contact(InputMessageContentContact {
            phone_number: String::from("+3800000000"),
            first_name: String::from("jhon"),
            last_name: None,
            vcard: None,
        });

        let actual_json = serde_json::to_string(&contact_content).unwrap();
        assert_eq!(expected_json, actual_json);
    }
}
