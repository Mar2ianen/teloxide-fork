use serde::{Deserialize, Serialize};

use crate::types::{InputFile, InputFileLike, MessageEntity, ParseMode, Seconds};

pub(super) struct WireFileReference(InputFile);

impl<'de> Deserialize<'de> for WireFileReference {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        super::input_file::deserialize_file_reference(deserializer).map(Self)
    }
}

impl From<WireFileReference> for InputFile {
    fn from(value: WireFileReference) -> Self {
        value.0
    }
}

#[derive(Default)]
pub(super) struct WireOptionalFileReference(Option<InputFile>);

impl<'de> Deserialize<'de> for WireOptionalFileReference {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        super::input_file::deserialize_optional_file_reference(deserializer).map(Self)
    }
}

impl From<WireOptionalFileReference> for Option<InputFile> {
    fn from(value: WireOptionalFileReference) -> Self {
        value.0
    }
}

macro_rules! input_media_wire {
    (
        $(#[$meta:meta])*
        pub struct $name:ident => $wire:ident {
            $(
                $(#[$field_meta:meta])*
                pub $field:ident: $ty:ty => $wire_ty:ty
            ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Serialize)]
        #[cfg_attr(test, derive(schemars::JsonSchema))]
        pub struct $name {
            $(
                $(#[$field_meta])*
                pub $field: $ty,
            )*
        }

        #[derive(Deserialize)]
        pub(super) struct $wire {
            $(
                $(#[$field_meta])*
                pub $field: $wire_ty,
            )*
        }

        impl From<$wire> for $name {
            fn from(wire: $wire) -> Self {
                Self {
                    $($field: wire.$field.into(),)*
                }
            }
        }
    };
}

/// This object represents the content of a media message to be sent.
///
/// [The official docs](https://core.telegram.org/bots/api#inputmedia).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "type")]
#[serde(rename_all = "snake_case")]
pub enum InputMedia {
    Photo(InputMediaPhoto),
    Video(InputMediaVideo),
    Animation(InputMediaAnimation),
    Audio(InputMediaAudio),
    Document(InputMediaDocument),
    LivePhoto(InputMediaLivePhoto),
}

impl InputFileLike for InputMedia {
    fn copy_into(&self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        match self {
            Self::Photo(media) => media.copy_into(only_attachments, into),
            Self::Video(media) => media.copy_into(only_attachments, into),
            Self::Animation(media) => media.copy_into(only_attachments, into),
            Self::Audio(media) => media.copy_into(only_attachments, into),
            Self::Document(media) => media.copy_into(only_attachments, into),
            Self::LivePhoto(media) => {
                media.media.copy_into(only_attachments, into);
                media.photo.copy_into(only_attachments, into);
            }
        }
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        match self {
            Self::Photo(media) => media.move_into(only_attachments, into),
            Self::Video(media) => media.move_into(only_attachments, into),
            Self::Animation(media) => media.move_into(only_attachments, into),
            Self::Audio(media) => media.move_into(only_attachments, into),
            Self::Document(media) => media.move_into(only_attachments, into),
            Self::LivePhoto(media) => {
                media.media.move_into(only_attachments, into);
                media.photo.move_into(only_attachments, into);
            }
        }
    }
}

impl InputFileLike for InputMediaPhoto {
    fn copy_into(&self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.media.copy_into(only_attachments, into);
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.media.move_into(only_attachments, into);
    }
}

impl InputFileLike for InputMediaVideo {
    fn copy_into(&self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.media.copy_into(only_attachments, into);
        self.thumbnail.copy_into(only_attachments, into);
        self.cover.copy_into(only_attachments, into);
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.media.move_into(only_attachments, into);
        self.thumbnail.move_into(only_attachments, into);
        self.cover.move_into(only_attachments, into);
    }
}

impl InputFileLike for InputMediaAnimation {
    fn copy_into(&self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.media.copy_into(only_attachments, into);
        self.thumbnail.copy_into(only_attachments, into);
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.media.move_into(only_attachments, into);
        self.thumbnail.move_into(only_attachments, into);
    }
}

impl InputFileLike for InputMediaAudio {
    fn copy_into(&self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.media.copy_into(only_attachments, into);
        self.thumbnail.copy_into(only_attachments, into);
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.media.move_into(only_attachments, into);
        self.thumbnail.move_into(only_attachments, into);
    }
}

impl InputFileLike for InputMediaDocument {
    fn copy_into(&self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.media.copy_into(only_attachments, into);
        self.thumbnail.copy_into(only_attachments, into);
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.media.move_into(only_attachments, into);
        self.thumbnail.move_into(only_attachments, into);
    }
}

input_media_wire! {
    /// Represents a photo to be sent.
    ///
    /// [The official docs](https://core.telegram.org/bots/api#inputmediaphoto).
    #[serde_with::skip_serializing_none]
    pub struct InputMediaPhoto => WireInputMediaPhoto {
        /// File to send.
        pub media: InputFile => WireFileReference,

        /// Caption of the photo to be sent, 0-1024 characters.
        pub caption: Option<String> => Option<String>,

        /// Send [Markdown] or [HTML], if you want Telegram apps to show [bold,
        /// italic, fixed-width text or inline URLs] in the media caption.
        ///
        /// [Markdown]: https://core.telegram.org/bots/api#markdown-style
        /// [HTML]: https://core.telegram.org/bots/api#html-style
        /// [bold, italic, fixed-width text or inline URLs]: https://core.telegram.org/bots/api#formatting-options
        pub parse_mode: Option<ParseMode> => Option<ParseMode>,

        /// List of special entities that appear in the caption, which can be
        /// specified instead of `parse_mode`.
        pub caption_entities: Option<Vec<MessageEntity>> => Option<Vec<MessageEntity>>,

        /// Pass `true`, if the caption must be shown above the message media.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub show_caption_above_media: bool => bool,

        /// Pass `true` if the photo needs to be covered with a spoiler animation.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub has_spoiler: bool => bool,
    }
}

impl InputMediaPhoto {
    pub const fn new(media: InputFile) -> Self {
        Self {
            media,
            caption: None,
            parse_mode: None,
            caption_entities: None,
            show_caption_above_media: false,
            has_spoiler: false,
        }
    }

    pub fn media(mut self, val: InputFile) -> Self {
        self.media = val;
        self
    }

    pub fn caption<S>(mut self, val: S) -> Self
    where
        S: Into<String>,
    {
        self.caption = Some(val.into());
        self
    }

    pub const fn parse_mode(mut self, val: ParseMode) -> Self {
        self.parse_mode = Some(val);
        self
    }

    pub fn caption_entities<C>(mut self, val: C) -> Self
    where
        C: IntoIterator<Item = MessageEntity>,
    {
        self.caption_entities = Some(val.into_iter().collect());
        self
    }

    pub fn show_caption_above_media(mut self, val: bool) -> Self {
        self.show_caption_above_media = val;
        self
    }

    /// Sets [`has_spoiler`] to `true`.
    ///
    /// [`has_spoiler`]: InputMediaPhoto::has_spoiler
    pub fn spoiler(mut self) -> Self {
        self.has_spoiler = true;
        self
    }
}

/// Represents a live photo to be sent.
///
/// [The official docs](https://core.telegram.org/bots/api#inputmedialivephoto).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputMediaLivePhoto {
    /// Video of the live photo to send.
    pub media: InputFile,

    /// Static photo to send.
    pub photo: InputFile,

    /// Caption of the live photo to be sent, 0-1024 characters.
    pub caption: Option<String>,

    /// Mode for parsing entities in the live photo caption.
    pub parse_mode: Option<ParseMode>,

    /// List of special entities that appear in the caption.
    pub caption_entities: Option<Vec<MessageEntity>>,

    /// Pass `true`, if the caption must be shown above the message media.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub show_caption_above_media: bool,

    /// Pass `true` if the live photo needs to be covered with a spoiler
    /// animation.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_spoiler: bool,
}

impl InputMediaLivePhoto {
    pub const fn new(media: InputFile, photo: InputFile) -> Self {
        Self {
            media,
            photo,
            caption: None,
            parse_mode: None,
            caption_entities: None,
            show_caption_above_media: false,
            has_spoiler: false,
        }
    }
}

/// Represents a location to be sent.
///
/// [The official docs](https://core.telegram.org/bots/api#inputmedialocation).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputMediaLocation {
    pub latitude: f64,
    pub longitude: f64,
    pub horizontal_accuracy: Option<f64>,
}

/// Represents a link to be sent.
///
/// [The official docs](https://core.telegram.org/bots/api#inputmedialink).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputMediaLink {
    pub url: String,
}

/// Represents a sticker file to be sent.
///
/// [The official docs](https://core.telegram.org/bots/api#inputmediasticker).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputMediaSticker {
    pub media: InputFile,
    pub emoji: Option<String>,
}

/// Represents a venue to be sent.
///
/// [The official docs](https://core.telegram.org/bots/api#inputmediavenue).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputMediaVenue {
    pub latitude: f64,
    pub longitude: f64,
    pub title: String,
    pub address: String,
    pub foursquare_id: Option<String>,
    pub foursquare_type: Option<String>,
    pub google_place_id: Option<String>,
    pub google_place_type: Option<String>,
}

input_media_wire! {
    /// Represents a video to be sent.
    ///
    /// [The official docs](https://core.telegram.org/bots/api#inputmediavideo).
    #[serde_with::skip_serializing_none]
    pub struct InputMediaVideo => WireInputMediaVideo {
        /// File to send.
        pub media: InputFile => WireFileReference,

        /// Thumbnail of the file sent; can be ignored if thumbnail generation
        /// for the file is supported server-side. The thumbnail should be in
        /// JPEG format and less than 200 kB in size. A thumbnail‘s width and
        /// height should not exceed 320. Ignored if the file is not uploaded
        /// using multipart/form-data.
        #[serde(default)]
        pub thumbnail: Option<InputFile> => WireOptionalFileReference,

        /// Cover for the video in the message. Pass a file_id to send a file that
        /// exists on the Telegram servers (recommended), pass an HTTP URL for
        /// Telegram to get a file from the Internet, or pass
        /// “attach://<file_attach_name>” to upload a new one using
        /// multipart/form-data under <file_attach_name> name
        #[serde(default)]
        pub cover: Option<InputFile> => WireOptionalFileReference,

        /// Start timestamp for the video in the message
        pub start_timestamp: Option<Seconds> => Option<Seconds>,

        /// Caption of the video to be sent, 0-1024 characters.
        pub caption: Option<String> => Option<String>,

        /// Send [Markdown] or [HTML], if you want Telegram apps to show [bold,
        /// italic, fixed-width text or inline URLs] in the media caption.
        ///
        /// [Markdown]: https://core.telegram.org/bots/api#markdown-style
        /// [HTML]: https://core.telegram.org/bots/api#html-style
        /// [bold, italic, fixed-width text or inline URLs]: https://core.telegram.org/bots/api#formatting-options
        pub parse_mode: Option<ParseMode> => Option<ParseMode>,

        /// List of special entities that appear in the caption, which can be
        /// specified instead of `parse_mode`.
        pub caption_entities: Option<Vec<MessageEntity>> => Option<Vec<MessageEntity>>,

        /// Pass `true`, if the caption must be shown above the message media.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub show_caption_above_media: bool => bool,

        /// Video width.
        pub width: Option<u32> => Option<u32>,

        /// Video height.
        pub height: Option<u32> => Option<u32>,

        /// Video duration.
        pub duration: Option<u32> => Option<u32>,

        /// Pass `true`, if the uploaded video is suitable for streaming.
        pub supports_streaming: Option<bool> => Option<bool>,

        /// Pass `true` if the video needs to be covered with a spoiler animation.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub has_spoiler: bool => bool,
    }
}

impl InputMediaVideo {
    pub const fn new(media: InputFile) -> Self {
        Self {
            media,
            thumbnail: None,
            caption: None,
            cover: None,
            start_timestamp: None,
            parse_mode: None,
            caption_entities: None,
            show_caption_above_media: false,
            width: None,
            height: None,
            duration: None,
            supports_streaming: None,
            has_spoiler: false,
        }
    }

    pub fn media(mut self, val: InputFile) -> Self {
        self.media = val;
        self
    }

    pub fn thumbnail(mut self, val: InputFile) -> Self {
        self.thumbnail = Some(val);
        self
    }

    pub fn caption<S>(mut self, val: S) -> Self
    where
        S: Into<String>,
    {
        self.caption = Some(val.into());
        self
    }

    pub fn cover(mut self, val: InputFile) -> Self {
        self.cover = Some(val);
        self
    }

    pub fn start_timestamp(mut self, val: Seconds) -> Self {
        self.start_timestamp = Some(val);
        self
    }

    pub const fn parse_mode(mut self, val: ParseMode) -> Self {
        self.parse_mode = Some(val);
        self
    }

    pub fn caption_entities<C>(mut self, val: C) -> Self
    where
        C: IntoIterator<Item = MessageEntity>,
    {
        self.caption_entities = Some(val.into_iter().collect());
        self
    }

    pub fn show_caption_above_media(mut self, val: bool) -> Self {
        self.show_caption_above_media = val;
        self
    }

    /// Set the video width in pixels.
    ///
    /// An existing typed `u16` must be widened explicitly:
    ///
    /// ```compile_fail,E0308
    /// use teloxide_core::types::{InputFile, InputMediaVideo};
    /// let old_width: u16 = 640;
    /// let video = InputMediaVideo::new(InputFile::file_id("id".into()));
    /// let _ = video.width(old_width);
    /// ```
    ///
    /// ```
    /// use teloxide_core::types::{InputFile, InputMediaVideo};
    /// let old_width: u16 = 640;
    /// let video = InputMediaVideo::new(InputFile::file_id("id".into()));
    /// assert_eq!(video.width(u32::from(old_width)).width, Some(640_u32));
    /// ```
    pub const fn width(mut self, val: u32) -> Self {
        self.width = Some(val);
        self
    }

    pub const fn height(mut self, val: u32) -> Self {
        self.height = Some(val);
        self
    }

    pub const fn duration(mut self, val: u32) -> Self {
        self.duration = Some(val);
        self
    }

    pub const fn supports_streaming(mut self, val: bool) -> Self {
        self.supports_streaming = Some(val);
        self
    }

    /// Sets [`has_spoiler`] to `true`.
    ///
    /// [`has_spoiler`]: InputMediaVideo::has_spoiler
    pub fn spoiler(mut self) -> Self {
        self.has_spoiler = true;
        self
    }
}

input_media_wire! {
    /// Represents an animation file (GIF or H.264/MPEG-4 AVC video without
    /// sound) to be sent.
    ///
    /// [The official docs](https://core.telegram.org/bots/api#inputmediaanimation).
    #[serde_with::skip_serializing_none]
    pub struct InputMediaAnimation => WireInputMediaAnimation {
        /// File to send.
        pub media: InputFile => WireFileReference,

        /// Thumbnail of the file sent; can be ignored if thumbnail generation
        /// for the file is supported server-side. The thumbnail should be in
        /// JPEG format and less than 200 kB in size. A thumbnail‘s width and
        /// height should not exceed 320. Ignored if the file is not uploaded
        /// using multipart/form-data.
        #[serde(default)]
        pub thumbnail: Option<InputFile> => WireOptionalFileReference,

        /// Caption of the animation to be sent, 0-1024 characters.
        pub caption: Option<String> => Option<String>,

        /// Send [Markdown] or [HTML], if you want Telegram apps to show [bold,
        /// italic, fixed-width text or inline URLs] in the media caption.
        ///
        /// [Markdown]: https://core.telegram.org/bots/api#markdown-style
        /// [HTML]: https://core.telegram.org/bots/api#html-style
        /// [bold, italic, fixed-width text or inline URLs]: https://core.telegram.org/bots/api#formatting-options
        pub parse_mode: Option<ParseMode> => Option<ParseMode>,

        /// List of special entities that appear in the caption, which can be
        /// specified instead of `parse_mode`.
        pub caption_entities: Option<Vec<MessageEntity>> => Option<Vec<MessageEntity>>,

        /// Pass `true`, if the caption must be shown above the message media.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub show_caption_above_media: bool => bool,

        /// Animation width.
        pub width: Option<u32> => Option<u32>,

        /// Animation height.
        pub height: Option<u32> => Option<u32>,

        /// Animation duration.
        pub duration: Option<u32> => Option<u32>,

        /// Pass `true` if the animation needs to be covered with a spoiler
        /// animation.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub has_spoiler: bool => bool,
    }
}

impl InputMediaAnimation {
    pub const fn new(media: InputFile) -> Self {
        Self {
            media,
            thumbnail: None,
            caption: None,
            parse_mode: None,
            width: None,
            height: None,
            duration: None,
            caption_entities: None,
            show_caption_above_media: false,
            has_spoiler: false,
        }
    }

    pub fn media(mut self, val: InputFile) -> Self {
        self.media = val;
        self
    }

    pub fn thumbnail(mut self, val: InputFile) -> Self {
        self.thumbnail = Some(val);
        self
    }

    pub fn caption<S>(mut self, val: S) -> Self
    where
        S: Into<String>,
    {
        self.caption = Some(val.into());
        self
    }

    pub const fn parse_mode(mut self, val: ParseMode) -> Self {
        self.parse_mode = Some(val);
        self
    }

    pub fn caption_entities<C>(mut self, val: C) -> Self
    where
        C: IntoIterator<Item = MessageEntity>,
    {
        self.caption_entities = Some(val.into_iter().collect());
        self
    }

    pub fn show_caption_above_media(mut self, val: bool) -> Self {
        self.show_caption_above_media = val;
        self
    }

    pub const fn width(mut self, val: u32) -> Self {
        self.width = Some(val);
        self
    }

    pub const fn height(mut self, val: u32) -> Self {
        self.height = Some(val);
        self
    }

    pub const fn duration(mut self, val: u32) -> Self {
        self.duration = Some(val);
        self
    }

    /// Sets [`has_spoiler`] to `true`.
    ///
    /// [`has_spoiler`]: InputMediaAnimation::has_spoiler
    pub fn spoiler(mut self) -> Self {
        self.has_spoiler = true;
        self
    }
}

input_media_wire! {
    /// Represents an audio file to be treated as music to be sent.
    ///
    /// [The official docs](https://core.telegram.org/bots/api#inputmediaaudio).
    #[serde_with::skip_serializing_none]
    pub struct InputMediaAudio => WireInputMediaAudio {
        /// File to send.
        pub media: InputFile => WireFileReference,

        /// Thumbnail of the file sent; can be ignored if thumbnail generation
        /// for the file is supported server-side. The thumbnail should be in
        /// JPEG format and less than 200 kB in size. A thumbnail‘s width and
        /// height should not exceed 320. Ignored if the file is not uploaded
        /// using multipart/form-data.
        #[serde(default)]
        pub thumbnail: Option<InputFile> => WireOptionalFileReference,

        /// Caption of the audio to be sent, 0-1024 characters.
        pub caption: Option<String> => Option<String>,

        /// Send [Markdown] or [HTML], if you want Telegram apps to show [bold,
        /// italic, fixed-width text or inline URLs] in the media caption.
        ///
        /// [Markdown]: https://core.telegram.org/bots/api#markdown-style
        /// [HTML]: https://core.telegram.org/bots/api#html-style
        /// [bold, italic, fixed-width text or inline URLs]: https://core.telegram.org/bots/api#formatting-options
        pub parse_mode: Option<ParseMode> => Option<ParseMode>,

        /// List of special entities that appear in the caption, which can be
        /// specified instead of `parse_mode`.
        pub caption_entities: Option<Vec<MessageEntity>> => Option<Vec<MessageEntity>>,

        /// Duration of the audio in seconds.
        pub duration: Option<u32> => Option<u32>,

        /// Performer of the audio.
        pub performer: Option<String> => Option<String>,

        /// Title of the audio.
        pub title: Option<String> => Option<String>,
    }
}

impl InputMediaAudio {
    pub const fn new(media: InputFile) -> Self {
        Self {
            media,
            thumbnail: None,
            caption: None,
            parse_mode: None,
            performer: None,
            title: None,
            duration: None,
            caption_entities: None,
        }
    }

    pub fn media(mut self, val: InputFile) -> Self {
        self.media = val;
        self
    }

    pub fn thumbnail(mut self, val: InputFile) -> Self {
        self.thumbnail = Some(val);
        self
    }

    pub fn caption<S>(mut self, val: S) -> Self
    where
        S: Into<String>,
    {
        self.caption = Some(val.into());
        self
    }

    pub const fn parse_mode(mut self, val: ParseMode) -> Self {
        self.parse_mode = Some(val);
        self
    }

    pub fn caption_entities<C>(mut self, val: C) -> Self
    where
        C: IntoIterator<Item = MessageEntity>,
    {
        self.caption_entities = Some(val.into_iter().collect());
        self
    }

    pub const fn duration(mut self, val: u32) -> Self {
        self.duration = Some(val);
        self
    }

    pub fn performer<S>(mut self, val: S) -> Self
    where
        S: Into<String>,
    {
        self.performer = Some(val.into());
        self
    }

    pub fn title<S>(mut self, val: S) -> Self
    where
        S: Into<String>,
    {
        self.title = Some(val.into());
        self
    }
}

input_media_wire! {
    /// Represents a general file to be sent.
    ///
    /// [The official docs](https://core.telegram.org/bots/api#inputmediadocument).
    #[serde_with::skip_serializing_none]
    pub struct InputMediaDocument => WireInputMediaDocument {
        /// File to send.
        pub media: InputFile => WireFileReference,

        /// Thumbnail of the file sent; can be ignored if thumbnail generation
        /// for the file is supported server-side. The thumbnail should be in
        /// JPEG format and less than 200 kB in size. A thumbnail‘s width and
        /// height should not exceed 320. Ignored if the file is not uploaded
        /// using multipart/form-data.
        #[serde(default)]
        pub thumbnail: Option<InputFile> => WireOptionalFileReference,

        /// Caption of the document to be sent, 0-1024 characters.
        pub caption: Option<String> => Option<String>,

        /// Send [Markdown] or [HTML], if you want Telegram apps to show [bold,
        /// italic, fixed-width text or inline URLs] in the media caption.
        ///
        /// [Markdown]: https://core.telegram.org/bots/api#markdown-style
        /// [HTML]: https://core.telegram.org/bots/api#html-style
        /// [bold, italic, fixed-width text or inline URLs]: https://core.telegram.org/bots/api#formatting-options
        pub parse_mode: Option<ParseMode> => Option<ParseMode>,

        /// List of special entities that appear in the caption, which can be
        /// specified instead of `parse_mode`.
        pub caption_entities: Option<Vec<MessageEntity>> => Option<Vec<MessageEntity>>,

        /// Disables automatic server-side content type detection for files uploaded
        /// using multipart/form-data. Always true, if the document is sent as part
        /// of an album.
        pub disable_content_type_detection: Option<bool> => Option<bool>,
    }
}

impl InputMediaDocument {
    pub const fn new(media: InputFile) -> Self {
        Self {
            media,
            thumbnail: None,
            caption: None,
            parse_mode: None,
            disable_content_type_detection: None,
            caption_entities: None,
        }
    }

    pub fn media(mut self, val: InputFile) -> Self {
        self.media = val;
        self
    }

    pub fn thumbnail(mut self, val: InputFile) -> Self {
        self.thumbnail = Some(val);
        self
    }

    pub fn caption<S>(mut self, val: S) -> Self
    where
        S: Into<String>,
    {
        self.caption = Some(val.into());
        self
    }

    pub const fn parse_mode(mut self, val: ParseMode) -> Self {
        self.parse_mode = Some(val);
        self
    }

    pub fn caption_entities<C>(mut self, val: C) -> Self
    where
        C: IntoIterator<Item = MessageEntity>,
    {
        self.caption_entities = Some(val.into_iter().collect());
        self
    }
}

impl From<InputMedia> for InputFile {
    fn from(media: InputMedia) -> InputFile {
        match media {
            InputMedia::Photo(InputMediaPhoto { media, .. })
            | InputMedia::Document(InputMediaDocument { media, .. })
            | InputMedia::Audio(InputMediaAudio { media, .. })
            | InputMedia::Animation(InputMediaAnimation { media, .. })
            | InputMedia::Video(InputMediaVideo { media, .. })
            | InputMedia::LivePhoto(InputMediaLivePhoto { media, .. }) => media,
        }
    }
}

impl InputMedia {
    /// Returns an iterator of all files in this input media.
    pub(crate) fn files(&self) -> impl Iterator<Item = &InputFile> {
        let (media, thumbnail, cover) = match self {
            Self::Photo(media) => (&media.media, None, None),
            Self::LivePhoto(media) => (&media.media, Some(&media.photo), None),
            Self::Document(media) => (&media.media, media.thumbnail.as_ref(), None),
            Self::Audio(media) => (&media.media, media.thumbnail.as_ref(), None),
            Self::Animation(media) => (&media.media, media.thumbnail.as_ref(), None),
            Self::Video(media) => (&media.media, media.thumbnail.as_ref(), media.cover.as_ref()),
        };
        std::iter::once(media).chain(thumbnail).chain(cover)
    }

    /// Returns an iterator of all mutable files in this input media.
    pub(crate) fn files_mut(&mut self) -> impl Iterator<Item = &mut InputFile> {
        let (media, thumbnail, cover) = match self {
            Self::Photo(media) => (&mut media.media, None, None),
            Self::LivePhoto(media) => (&mut media.media, Some(&mut media.photo), None),
            Self::Document(media) => (&mut media.media, media.thumbnail.as_mut(), None),
            Self::Audio(media) => (&mut media.media, media.thumbnail.as_mut(), None),
            Self::Animation(media) => (&mut media.media, media.thumbnail.as_mut(), None),
            Self::Video(media) => {
                (&mut media.media, media.thumbnail.as_mut(), media.cover.as_mut())
            }
        };
        std::iter::once(media).chain(thumbnail).chain(cover)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_wire_helper_preserves_wide_and_missing_dimensions() {
        let wire: WireInputMediaVideo =
            serde_json::from_str(r#"{"media":"fixture","width":65536,"duration":4294967295}"#)
                .unwrap();
        let video = InputMediaVideo::from(wire);
        assert_eq!(video.width, Some(65_536_u32));
        assert_eq!(video.height, None);
        assert_eq!(video.duration, Some(u32::MAX));
        let encoded = serde_json::to_value(video).unwrap();
        assert_eq!(encoded["width"], 65_536_u32);
        assert_eq!(encoded["duration"], u32::MAX);
        assert!(encoded.get("height").is_none());
    }

    fn local_file() -> InputFile {
        InputFile::memory(vec![1_u8])
    }

    #[test]
    fn video_files_include_media_thumbnail_and_cover() {
        let mut video = InputMedia::Video(
            InputMediaVideo::new(local_file()).thumbnail(local_file()).cover(local_file()),
        );

        assert_eq!(video.files().count(), 3);
        assert_eq!(video.files_mut().count(), 3);
    }

    #[test]
    fn files_counts_omit_absent_thumbnail_and_cover() {
        let mut video = InputMedia::Video(InputMediaVideo::new(local_file()));
        assert_eq!(video.files().count(), 1);
        assert_eq!(video.files_mut().count(), 1);

        let mut video = InputMedia::Video(InputMediaVideo::new(local_file()).cover(local_file()));
        assert_eq!(video.files().count(), 2);
        assert_eq!(video.files_mut().count(), 2);

        let mut document = InputMedia::Document(InputMediaDocument::new(local_file()));
        assert_eq!(document.files().count(), 1);
        assert_eq!(document.files_mut().count(), 1);

        let mut photo = InputMedia::Photo(InputMediaPhoto::new(local_file()));
        assert_eq!(photo.files().count(), 1);
        assert_eq!(photo.files_mut().count(), 1);
    }

    #[test]
    fn live_photo_files_include_video_and_photo() {
        let mut live_photo =
            InputMedia::LivePhoto(InputMediaLivePhoto::new(local_file(), local_file()));

        assert_eq!(live_photo.files().count(), 2);
        assert_eq!(live_photo.files_mut().count(), 2);
    }

    #[test]
    fn photo_serialize() {
        let expected_json = r#"{"type":"photo","media":"123456"}"#;
        let photo = InputMedia::Photo(InputMediaPhoto {
            media: InputFile::file_id("123456".into()),
            caption: None,
            parse_mode: None,
            caption_entities: None,
            show_caption_above_media: false,
            has_spoiler: false,
        });

        let actual_json = serde_json::to_string(&photo).unwrap();
        assert_eq!(expected_json, actual_json);
    }

    #[test]
    fn video_serialize() {
        let expected_json = r#"{"type":"video","media":"123456"}"#;
        let video = InputMedia::Video(InputMediaVideo {
            media: InputFile::file_id("123456".into()),
            thumbnail: None,
            cover: None,
            start_timestamp: None,
            caption: None,
            parse_mode: None,
            width: None,
            height: None,
            duration: None,
            supports_streaming: None,
            caption_entities: None,
            show_caption_above_media: false,
            has_spoiler: false,
        });

        let actual_json = serde_json::to_string(&video).unwrap();
        assert_eq!(expected_json, actual_json);
    }

    #[test]
    fn animation_serialize() {
        let expected_json = r#"{"type":"animation","media":"123456"}"#;
        let video = InputMedia::Animation(InputMediaAnimation {
            media: InputFile::file_id("123456".into()),
            thumbnail: None,
            caption: None,
            parse_mode: None,
            width: None,
            height: None,
            duration: None,
            caption_entities: None,
            show_caption_above_media: false,
            has_spoiler: false,
        });

        let actual_json = serde_json::to_string(&video).unwrap();
        assert_eq!(expected_json, actual_json);
    }

    #[test]
    fn audio_serialize() {
        let expected_json = r#"{"type":"audio","media":"123456"}"#;
        let video = InputMedia::Audio(InputMediaAudio {
            media: InputFile::file_id("123456".into()),
            thumbnail: None,
            caption: None,
            parse_mode: None,
            duration: None,
            performer: None,
            title: None,
            caption_entities: None,
        });

        let actual_json = serde_json::to_string(&video).unwrap();
        assert_eq!(expected_json, actual_json);
    }

    #[test]
    fn document_serialize() {
        let expected_json = r#"{"type":"document","media":"123456"}"#;
        let video = InputMedia::Document(InputMediaDocument {
            media: InputFile::file_id("123456".into()),
            thumbnail: None,
            caption: None,
            parse_mode: None,
            caption_entities: None,
            disable_content_type_detection: None,
        });

        let actual_json = serde_json::to_string(&video).unwrap();
        assert_eq!(expected_json, actual_json);
    }

    #[test]
    fn files_visit_distinct_files_in_field_order() {
        fn named(name: &str) -> InputFile {
            InputFile::memory(vec![1_u8]).file_name(name.to_owned())
        }
        let (m, t, c) = (named("m"), named("t"), named("c"));
        let expected = vec![m.id().to_owned(), t.id().to_owned(), c.id().to_owned()];
        let mut video = InputMedia::Video(InputMediaVideo::new(m).thumbnail(t).cover(c));
        let ids =
            |media: &InputMedia| media.files().map(|file| file.id().to_owned()).collect::<Vec<_>>();
        assert_eq!(ids(&video), expected);
        assert_eq!(video.files_mut().map(|f| f.id().to_owned()).collect::<Vec<_>>(), expected);

        // Mutable traversal reaches the same slots: replacing the second
        // file changes only the thumbnail identity.
        *video.files_mut().nth(1).unwrap() = InputFile::file_id("changed".into());
        let after = ids(&video);
        assert_eq!(after[0], expected[0]);
        assert_ne!(after[1], expected[1]);
        assert_eq!(after[2], expected[2]);

        let (m, t) = (named("m"), named("t"));
        let expected = vec![m.id().to_owned(), t.id().to_owned()];
        let document = InputMedia::Document(InputMediaDocument::new(m).thumbnail(t));
        assert_eq!(ids(&document), expected);

        let (m, p) = (named("m"), named("p"));
        let expected = vec![m.id().to_owned(), p.id().to_owned()];
        let live = InputMedia::LivePhoto(InputMediaLivePhoto::new(m, p));
        assert_eq!(ids(&live), expected);
    }

    #[test]
    fn variant_tags_match_pinned_ir_consts() {
        // Hunt (codegen IR wire differential): every InputMedia
        // variant must serialize the `type` constant the pinned Bot
        // API 10.5 IR declares for its element object (Animation ->
        // "animation", LivePhoto -> "live_photo", ...), and the IR
        // element set must match the enum's variant set exactly.
        use crate::types::FileId;
        let file = || InputFile::file_id(FileId("fixture-file-id".to_owned()));
        let variants: Vec<(&str, InputMedia)> = vec![
            ("InputMediaPhoto", InputMedia::Photo(InputMediaPhoto::new(file()))),
            ("InputMediaVideo", InputMedia::Video(InputMediaVideo::new(file()))),
            ("InputMediaAnimation", InputMedia::Animation(InputMediaAnimation::new(file()))),
            ("InputMediaAudio", InputMedia::Audio(InputMediaAudio::new(file()))),
            ("InputMediaDocument", InputMedia::Document(InputMediaDocument::new(file()))),
            (
                "InputMediaLivePhoto",
                InputMedia::LivePhoto(InputMediaLivePhoto::new(file(), file())),
            ),
        ];
        assert_eq!(variants.len(), 6);

        let ir: serde_json::Value =
            serde_json::from_str(include_str!("../codegen/bot_api_ir.json")).unwrap();
        let objects = ir["objects"].as_array().unwrap();
        let union = objects.iter().find(|o| o["name"] == "InputMedia").expect("InputMedia in IR");
        let mut expected: std::collections::BTreeMap<&str, &str> =
            std::collections::BTreeMap::new();
        for element in union["elements"].as_array().unwrap() {
            let name = element["name"].as_str().unwrap();
            let object = objects.iter().find(|o| o["name"] == name).expect("element object in IR");
            let type_field = object["fields"]
                .as_array()
                .unwrap()
                .iter()
                .find(|f| f["name"] == "type")
                .expect("type field in IR element");
            let tag_type = &type_field["type"];
            assert!(tag_type["default"].is_null(), "{name}.type is not a default");
            let tag = tag_type["const"].as_str().expect("type const in IR");
            assert!(expected.insert(name, tag).is_none(), "duplicate IR element {name}");
        }
        assert_eq!(expected.len(), 6, "IR InputMedia element count changed");

        for (element_name, media) in &variants {
            let value = serde_json::to_value(media).unwrap();
            let tag = value["type"].as_str().expect("serialized type tag");
            assert_eq!(
                Some(tag),
                expected.get(*element_name).copied(),
                "InputMedia::{element_name} tag must match pinned IR default"
            );
        }
    }
}
