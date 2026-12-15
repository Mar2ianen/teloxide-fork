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

/// A media item that may be sent as part of a media group via
/// `sendMediaGroup`.
///
/// The general [`InputMedia`] union also includes `Animation`, which
/// `sendMediaGroup` does not accept, so media-group items use this
/// restricted union instead. The wire format of the permitted items is
/// identical to the corresponding [`InputMedia`] variants.
///
/// Animation cannot enter a media group. This pins rejection of the
/// whole [`InputMedia`] item type (E0271), not an Animation-specific
/// runtime check:
///
/// ```compile_fail,E0271
/// use teloxide_core::payloads::SendMediaGroup;
/// use teloxide_core::types::{ChatId, InputFile, InputMedia, InputMediaAnimation};
/// let _group = SendMediaGroup::new(
///     ChatId(1),
///     [InputMedia::Animation(InputMediaAnimation::new(InputFile::url(
///         "https://example.com/a.gif".parse().unwrap(),
///     )))],
/// );
/// ```
///
/// The pre-#137 collection type is rejected too, even when every item
/// wraps an otherwise-permitted variant:
///
/// ```compile_fail,E0271
/// use teloxide_core::payloads::SendMediaGroup;
/// use teloxide_core::types::{ChatId, InputFile, InputMedia, InputMediaPhoto};
/// let old: Vec<InputMedia> = vec![InputMedia::Photo(InputMediaPhoto::new(
///     InputFile::file_id("id".into()),
/// ))];
/// let _group = SendMediaGroup::new(ChatId(1), old);
/// ```
///
/// Every permitted type converts into a group item, and a group item
/// converts back into the general [`InputMedia`] without loss:
///
/// ```
/// use teloxide_core::types::{InputFile, InputMedia, InputMediaGroupItem, InputMediaPhoto};
/// let item = InputMediaGroupItem::from(InputMediaPhoto::new(InputFile::file_id("id".into())));
/// assert_eq!(
///     InputMedia::from(item),
///     InputMedia::Photo(InputMediaPhoto::new(InputFile::file_id("id".into())))
/// );
/// ```
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "type")]
#[serde(rename_all = "snake_case")]
pub enum InputMediaGroupItem {
    Photo(InputMediaPhoto),
    LivePhoto(InputMediaLivePhoto),
    Video(InputMediaVideo),
    Audio(InputMediaAudio),
    Document(InputMediaDocument),
}

impl From<InputMediaPhoto> for InputMediaGroupItem {
    fn from(media: InputMediaPhoto) -> Self {
        Self::Photo(media)
    }
}

impl From<InputMediaLivePhoto> for InputMediaGroupItem {
    fn from(media: InputMediaLivePhoto) -> Self {
        Self::LivePhoto(media)
    }
}

impl From<InputMediaVideo> for InputMediaGroupItem {
    fn from(media: InputMediaVideo) -> Self {
        Self::Video(media)
    }
}

impl From<InputMediaAudio> for InputMediaGroupItem {
    fn from(media: InputMediaAudio) -> Self {
        Self::Audio(media)
    }
}

impl From<InputMediaDocument> for InputMediaGroupItem {
    fn from(media: InputMediaDocument) -> Self {
        Self::Document(media)
    }
}

impl From<InputMediaGroupItem> for InputMedia {
    fn from(item: InputMediaGroupItem) -> Self {
        match item {
            InputMediaGroupItem::Photo(media) => Self::Photo(media),
            InputMediaGroupItem::LivePhoto(media) => Self::LivePhoto(media),
            InputMediaGroupItem::Video(media) => Self::Video(media),
            InputMediaGroupItem::Audio(media) => Self::Audio(media),
            InputMediaGroupItem::Document(media) => Self::Document(media),
        }
    }
}

/// Converts a general [`InputMedia`] into a media-group item.
///
/// Returns the original value back as the error for `Animation`, which
/// `sendMediaGroup` does not accept. No value is silently dropped or
/// reinterpreted.
impl TryFrom<InputMedia> for InputMediaGroupItem {
    type Error = InputMedia;

    fn try_from(media: InputMedia) -> Result<Self, Self::Error> {
        match media {
            InputMedia::Photo(media) => Ok(Self::Photo(media)),
            InputMedia::LivePhoto(media) => Ok(Self::LivePhoto(media)),
            InputMedia::Video(media) => Ok(Self::Video(media)),
            InputMedia::Audio(media) => Ok(Self::Audio(media)),
            InputMedia::Document(media) => Ok(Self::Document(media)),
            InputMedia::Animation(_) => Err(media),
        }
    }
}

impl InputFileLike for InputMediaGroupItem {
    fn copy_into(&self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        match self {
            Self::Photo(media) => media.copy_into(only_attachments, into),
            Self::LivePhoto(media) => {
                media.media.copy_into(only_attachments, into);
                media.photo.copy_into(only_attachments, into);
            }
            Self::Video(media) => media.copy_into(only_attachments, into),
            Self::Audio(media) => media.copy_into(only_attachments, into),
            Self::Document(media) => media.copy_into(only_attachments, into),
        }
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        match self {
            Self::Photo(media) => media.move_into(only_attachments, into),
            Self::LivePhoto(media) => {
                media.media.move_into(only_attachments, into);
                media.photo.move_into(only_attachments, into);
            }
            Self::Video(media) => media.move_into(only_attachments, into),
            Self::Audio(media) => media.move_into(only_attachments, into),
            Self::Document(media) => media.move_into(only_attachments, into),
        }
    }
}

impl InputMediaGroupItem {
    /// Returns an iterator of all files in this media-group item.
    pub(crate) fn files(&self) -> impl Iterator<Item = &InputFile> {
        let (media, thumbnail, cover) = match self {
            Self::Photo(media) => (&media.media, None, None),
            Self::LivePhoto(media) => (&media.media, Some(&media.photo), None),
            Self::Document(media) => (&media.media, media.thumbnail.as_ref(), None),
            Self::Audio(media) => (&media.media, media.thumbnail.as_ref(), None),
            Self::Video(media) => (&media.media, media.thumbnail.as_ref(), media.cover.as_ref()),
        };
        std::iter::once(media).chain(thumbnail).chain(cover)
    }

    /// Returns an iterator of all mutable files in this media-group item.
    pub(crate) fn files_mut(&mut self) -> impl Iterator<Item = &mut InputFile> {
        let (media, thumbnail, cover) = match self {
            Self::Photo(media) => (&mut media.media, None, None),
            Self::LivePhoto(media) => (&mut media.media, Some(&mut media.photo), None),
            Self::Document(media) => (&mut media.media, media.thumbnail.as_mut(), None),
            Self::Audio(media) => (&mut media.media, media.thumbnail.as_mut(), None),
            Self::Video(media) => {
                (&mut media.media, media.thumbnail.as_mut(), media.cover.as_mut())
            }
        };
        std::iter::once(media).chain(thumbnail).chain(cover)
    }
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
    fn media_group_item_wire_matches_permitted_input_media_variants() {
        let file = || InputFile::file_id("123456".into());
        let pairs: Vec<(InputMedia, InputMediaGroupItem)> = vec![
            (
                InputMedia::Photo(InputMediaPhoto::new(file())),
                InputMediaGroupItem::from(InputMediaPhoto::new(file())),
            ),
            (
                InputMedia::LivePhoto(InputMediaLivePhoto::new(file(), file())),
                InputMediaGroupItem::from(InputMediaLivePhoto::new(file(), file())),
            ),
            (
                InputMedia::Video(InputMediaVideo::new(file())),
                InputMediaGroupItem::from(InputMediaVideo::new(file())),
            ),
            (
                InputMedia::Audio(InputMediaAudio::new(file())),
                InputMediaGroupItem::from(InputMediaAudio::new(file())),
            ),
            (
                InputMedia::Document(InputMediaDocument::new(file())),
                InputMediaGroupItem::from(InputMediaDocument::new(file())),
            ),
        ];
        assert_eq!(pairs.len(), 5);
        for (general, item) in pairs {
            assert_eq!(
                serde_json::to_string(&item).unwrap(),
                serde_json::to_string(&general).unwrap(),
                "wire shape must be identical for permitted items"
            );
            // Lossless back-conversion into the general union.
            assert_eq!(InputMedia::from(item.clone()), general);
            // Fallible conversion of permitted variants succeeds.
            assert_eq!(InputMediaGroupItem::try_from(general).unwrap(), item);
        }
    }

    #[test]
    fn media_group_item_try_from_rejects_animation_without_losing_it() {
        let animation =
            InputMedia::Animation(InputMediaAnimation::new(InputFile::file_id("123456".into())));
        let returned = InputMediaGroupItem::try_from(animation.clone())
            .expect_err("Animation is not a permitted media-group item");
        assert_eq!(returned, animation, "the original value comes back intact");
    }

    #[test]
    fn media_group_item_files_visit_live_photo_media_and_photo_in_order() {
        fn named(name: &str) -> InputFile {
            InputFile::memory(vec![1_u8]).file_name(name.to_owned())
        }
        let (m, p) = (named("m"), named("p"));
        let expected = vec![m.id().to_owned(), p.id().to_owned()];
        let mut item = InputMediaGroupItem::from(InputMediaLivePhoto::new(m, p));
        assert_eq!(item.files().map(|f| f.id().to_owned()).collect::<Vec<_>>(), expected);
        assert_eq!(item.files_mut().map(|f| f.id().to_owned()).collect::<Vec<_>>(), expected);

        let video = InputMediaGroupItem::from(InputMediaVideo::new(named("m")));
        assert_eq!(video.files().count(), 1);

        // Video thumbnail+cover and Audio/Document thumbnails are visited
        // in field order, mirroring InputMedia traversal.
        let (m, t, c) = (named("m"), named("t"), named("c"));
        let expected = vec![m.id().to_owned(), t.id().to_owned(), c.id().to_owned()];
        let mut video = InputMediaGroupItem::from(InputMediaVideo::new(m).thumbnail(t).cover(c));
        assert_eq!(video.files().map(|f| f.id().to_owned()).collect::<Vec<_>>(), expected);
        assert_eq!(video.files_mut().map(|f| f.id().to_owned()).collect::<Vec<_>>(), expected);

        let (m, t) = (named("m"), named("t"));
        let expected = vec![m.id().to_owned(), t.id().to_owned()];
        let audio = InputMediaGroupItem::from(InputMediaAudio::new(m).thumbnail(t));
        assert_eq!(audio.files().map(|f| f.id().to_owned()).collect::<Vec<_>>(), expected);

        let (m, t) = (named("m"), named("t"));
        let expected = vec![m.id().to_owned(), t.id().to_owned()];
        let document = InputMediaGroupItem::from(InputMediaDocument::new(m).thumbnail(t));
        assert_eq!(document.files().map(|f| f.id().to_owned()).collect::<Vec<_>>(), expected);
    }

    // Traversal drift guard (#137 review): for every permitted type,
    // InputMediaGroupItem must traverse exactly the same distinct
    // files, in the same order, as the corresponding InputMedia
    // variant — via files()/files_mut() and via InputFileLike
    // copy_into/move_into. Clones made after id initialization share
    // attachment identity, so paired variants built from clones of one
    // initialized file per slot must yield identical id sequences.
    #[test]
    fn media_group_item_traversal_matches_input_media_for_all_permitted_types() {
        fn named(slot: &str) -> InputFile {
            // Distinct contents per slot as well as distinct names.
            let file = InputFile::memory(slot.as_bytes().to_vec()).file_name(slot.to_owned());
            let _ = file.id();
            file
        }
        fn files_ids(media: &InputMedia) -> Vec<String> {
            media.files().map(|f| f.id().to_owned()).collect()
        }
        fn item_files_ids(item: &InputMediaGroupItem) -> Vec<String> {
            item.files().map(|f| f.id().to_owned()).collect()
        }
        fn copy_ids<T: InputFileLike>(value: &T) -> Vec<String> {
            let mut ids = Vec::new();
            value.copy_into(false, &mut |file| ids.push(file.id().to_owned()));
            ids
        }
        fn move_ids<T: InputFileLike>(value: &mut T) -> Vec<String> {
            let mut ids = Vec::new();
            value.move_into(false, &mut |file| ids.push(file.id().to_owned()));
            ids
        }

        let photo_m = named("photo-media");
        let live_m = named("live-media");
        let live_p = named("live-photo");
        let video_m = named("video-media");
        let video_t = named("video-thumbnail");
        let video_c = named("video-cover");
        let audio_m = named("audio-media");
        let audio_t = named("audio-thumbnail");
        let doc_m = named("document-media");
        let doc_t = named("document-thumbnail");

        let pairs: Vec<(InputMedia, InputMediaGroupItem, Vec<String>)> = vec![
            (
                InputMedia::Photo(InputMediaPhoto::new(photo_m.clone())),
                InputMediaGroupItem::from(InputMediaPhoto::new(photo_m.clone())),
                vec![photo_m.id().to_owned()],
            ),
            (
                InputMedia::LivePhoto(InputMediaLivePhoto::new(live_m.clone(), live_p.clone())),
                InputMediaGroupItem::from(InputMediaLivePhoto::new(live_m.clone(), live_p.clone())),
                vec![live_m.id().to_owned(), live_p.id().to_owned()],
            ),
            (
                InputMedia::Video(
                    InputMediaVideo::new(video_m.clone())
                        .thumbnail(video_t.clone())
                        .cover(video_c.clone()),
                ),
                InputMediaGroupItem::from(
                    InputMediaVideo::new(video_m.clone())
                        .thumbnail(video_t.clone())
                        .cover(video_c.clone()),
                ),
                vec![video_m.id().to_owned(), video_t.id().to_owned(), video_c.id().to_owned()],
            ),
            (
                InputMedia::Audio(InputMediaAudio::new(audio_m.clone()).thumbnail(audio_t.clone())),
                InputMediaGroupItem::from(
                    InputMediaAudio::new(audio_m.clone()).thumbnail(audio_t.clone()),
                ),
                vec![audio_m.id().to_owned(), audio_t.id().to_owned()],
            ),
            (
                InputMedia::Document(
                    InputMediaDocument::new(doc_m.clone()).thumbnail(doc_t.clone()),
                ),
                InputMediaGroupItem::from(
                    InputMediaDocument::new(doc_m.clone()).thumbnail(doc_t.clone()),
                ),
                vec![doc_m.id().to_owned(), doc_t.id().to_owned()],
            ),
        ];
        assert_eq!(pairs.len(), 5);

        for (general, item, expected) in &pairs {
            assert_eq!(files_ids(general), *expected, "general files(): {general:?}");
            assert_eq!(item_files_ids(item), *expected, "group files(): {item:?}");
            assert_eq!(copy_ids(general), *expected, "general copy_into: {general:?}");
            assert_eq!(copy_ids(item), *expected, "group copy_into: {item:?}");
            assert_eq!(InputMedia::from(item.clone()), *general);
            assert_eq!(InputMediaGroupItem::try_from(general.clone()).unwrap(), *item);
        }

        // files_mut()/move_into consume traversal; rebuild fresh pairs
        // from the same initialized slot files so moved-out slots in
        // one pair cannot mask drift in the other.
        let fresh_pairs: Vec<(InputMedia, InputMediaGroupItem)> = vec![
            (
                InputMedia::Photo(InputMediaPhoto::new(photo_m.clone())),
                InputMediaGroupItem::from(InputMediaPhoto::new(photo_m.clone())),
            ),
            (
                InputMedia::LivePhoto(InputMediaLivePhoto::new(live_m.clone(), live_p.clone())),
                InputMediaGroupItem::from(InputMediaLivePhoto::new(live_m.clone(), live_p.clone())),
            ),
            (
                InputMedia::Video(
                    InputMediaVideo::new(video_m.clone())
                        .thumbnail(video_t.clone())
                        .cover(video_c.clone()),
                ),
                InputMediaGroupItem::from(
                    InputMediaVideo::new(video_m.clone())
                        .thumbnail(video_t.clone())
                        .cover(video_c.clone()),
                ),
            ),
            (
                InputMedia::Audio(InputMediaAudio::new(audio_m.clone()).thumbnail(audio_t.clone())),
                InputMediaGroupItem::from(
                    InputMediaAudio::new(audio_m.clone()).thumbnail(audio_t.clone()),
                ),
            ),
            (
                InputMedia::Document(
                    InputMediaDocument::new(doc_m.clone()).thumbnail(doc_t.clone()),
                ),
                InputMediaGroupItem::from(
                    InputMediaDocument::new(doc_m.clone()).thumbnail(doc_t.clone()),
                ),
            ),
        ];
        for (idx, (mut general, mut item)) in fresh_pairs.into_iter().enumerate() {
            let expected = &pairs[idx].2;
            assert_eq!(
                general.files_mut().map(|f| f.id().to_owned()).collect::<Vec<_>>(),
                *expected,
                "general files_mut(): {general:?}"
            );
            assert_eq!(
                item.files_mut().map(|f| f.id().to_owned()).collect::<Vec<_>>(),
                *expected,
                "group files_mut(): {item:?}"
            );
            assert_eq!(move_ids(&mut general), *expected, "general move_into: {general:?}");
            assert_eq!(move_ids(&mut item), *expected, "group move_into: {item:?}");
        }
    }
}
