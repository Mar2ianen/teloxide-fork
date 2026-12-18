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
/// An animation cannot enter a media group:
///
/// ```compile_fail,E0271
/// use teloxide_core::payloads::SendMediaGroup;
/// use teloxide_core::types::{ChatId, InputFile, InputMediaAnimation};
/// let animation = InputMediaAnimation::new(InputFile::file_id("id".into()));
/// let _ = SendMediaGroup::new(ChatId(1), [animation]);
/// ```
///
/// Even a general media collection containing a photo must be converted:
///
/// ```compile_fail,E0271
/// use teloxide_core::payloads::SendMediaGroup;
/// use teloxide_core::types::{ChatId, InputFile, InputMedia, InputMediaPhoto};
/// let photo = InputMedia::Photo(InputMediaPhoto::new(InputFile::file_id("id".into())));
/// let _ = SendMediaGroup::new(ChatId(1), vec![photo]);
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
        self.visit_file_refs(&mut |file| file.copy_into(only_attachments, into));
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.visit_files_mut(&mut |file| file.move_into(only_attachments, into));
    }

    fn visit_file_refs<'a>(&'a self, visit: &mut dyn FnMut(&'a InputFile)) -> bool {
        self.files().for_each(visit);
        true
    }

    fn visit_files_mut(&mut self, visit: &mut dyn FnMut(&mut InputFile)) {
        self.files_mut().for_each(visit);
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
            assert_eq!(
                serde_json::to_string(&item).unwrap(),
                serde_json::to_string(&media).unwrap()
            );
            assert_eq!(ron::to_string(&item).unwrap(), ron::to_string(&media).unwrap());
            assert_eq!(InputMedia::from(item), media);
        }
    }

    #[test]
    fn animation_is_returned_unchanged_instead_of_coercing_it() {
        let animation =
            InputMedia::Animation(InputMediaAnimation::new(InputFile::file_id("animation".into())));
        assert_eq!(InputMediaGroupItem::try_from(animation.clone()).unwrap_err(), animation);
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
