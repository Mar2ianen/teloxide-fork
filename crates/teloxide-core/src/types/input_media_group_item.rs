use serde::Serialize;

use super::{
    InputFile, InputFileLike, InputMedia, InputMediaAudio, InputMediaDocument, InputMediaLivePhoto,
    InputMediaPhoto, InputMediaVideo,
};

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
        self.files().for_each(|file| file.copy_into(only_attachments, into));
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.files_mut().for_each(|file| file.move_into(only_attachments, into));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::InputMediaAnimation;

    #[test]
    fn permitted_items_keep_the_same_wire_shape_and_round_trip_without_loss() {
        let file = || InputFile::file_id("file".into());
        let cases = [
            InputMedia::Photo(InputMediaPhoto::new(file())),
            InputMedia::Video(InputMediaVideo::new(file())),
            InputMedia::Audio(InputMediaAudio::new(file())),
            InputMedia::Document(InputMediaDocument::new(file())),
            InputMedia::LivePhoto(InputMediaLivePhoto::new(file(), file())),
        ];
        for media in cases {
            let item = InputMediaGroupItem::try_from(media.clone()).unwrap();
            assert_eq!(serde_json::to_value(&item).unwrap(), serde_json::to_value(&media).unwrap());
            assert_eq!(InputMedia::from(item), media);
        }
    }

    #[test]
    fn animation_is_returned_unchanged_instead_of_coercing_it() {
        let animation =
            InputMedia::Animation(InputMediaAnimation::new(InputFile::file_id("animation".into())));
        assert_eq!(InputMediaGroupItem::try_from(animation.clone()).unwrap_err(), animation);
    }
}
