use serde::{Deserialize, Serialize};

use crate::types::{
    Animation, Audio, Document, InputFile, InputFileLike, LivePhoto, Location, PhotoSize, Sticker,
    Venue, Video,
};

/// This object describes a link shown as poll media.
///
/// [The official docs](https://core.telegram.org/bots/api#link).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Link {
    /// URL of the link.
    pub url: String,
}

/// This object describes media attached to a poll description, quiz
/// explanation, or poll option.
///
/// [The official docs](https://core.telegram.org/bots/api#pollmedia).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct PollMedia {
    pub animation: Option<Box<Animation>>,
    pub audio: Option<Box<Audio>>,
    pub document: Option<Box<Document>>,
    pub link: Option<Link>,
    pub live_photo: Option<Box<LivePhoto>>,
    pub location: Option<Location>,
    pub photo: Option<Vec<PhotoSize>>,
    pub sticker: Option<Box<Sticker>>,
    pub venue: Option<Box<Venue>>,
    pub video: Option<Box<Video>>,
}

/// Content of a poll description or quiz explanation to be sent.
///
/// [The official docs](https://core.telegram.org/bots/api#inputpollmedia).
#[derive(Clone, Debug)]
#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "type")]
#[serde(rename_all = "snake_case")]
pub enum InputPollMedia {
    Animation(crate::types::InputMediaAnimation),
    Audio(crate::types::InputMediaAudio),
    Document(crate::types::InputMediaDocument),
    LivePhoto(crate::types::InputMediaLivePhoto),
    Location(crate::types::InputMediaLocation),
    Photo(crate::types::InputMediaPhoto),
    Venue(crate::types::InputMediaVenue),
    Video(crate::types::InputMediaVideo),
}

/// Content of a poll option to be sent.
///
/// [The official docs](https://core.telegram.org/bots/api#inputpolloptionmedia).
#[derive(Clone, Debug)]
#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "type")]
#[serde(rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
pub enum InputPollOptionMedia {
    Animation(crate::types::InputMediaAnimation),
    Link(crate::types::InputMediaLink),
    LivePhoto(crate::types::InputMediaLivePhoto),
    Location(crate::types::InputMediaLocation),
    Photo(crate::types::InputMediaPhoto),
    Sticker(crate::types::InputMediaSticker),
    Venue(crate::types::InputMediaVenue),
    Video(crate::types::InputMediaVideo),
}

impl InputFileLike for InputPollMedia {
    fn copy_into(&self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        for file in self.files() {
            file.copy_into(only_attachments, into);
        }
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        for file in self.files_mut() {
            file.move_into(only_attachments, into);
        }
    }
}

impl InputPollMedia {
    pub(crate) fn files(&self) -> impl Iterator<Item = &InputFile> {
        let (media, thumbnail, cover) = match self {
            Self::Animation(media) => (Some(&media.media), media.thumbnail.as_ref(), None),
            Self::Audio(media) => (Some(&media.media), media.thumbnail.as_ref(), None),
            Self::Document(media) => (Some(&media.media), media.thumbnail.as_ref(), None),
            Self::LivePhoto(media) => (Some(&media.media), Some(&media.photo), None),
            Self::Photo(media) => (Some(&media.media), None, None),
            Self::Video(media) => {
                (Some(&media.media), media.thumbnail.as_ref(), media.cover.as_ref())
            }
            Self::Location(_) | Self::Venue(_) => (None, None, None),
        };
        media.into_iter().chain(thumbnail).chain(cover)
    }

    pub(crate) fn files_mut(&mut self) -> impl Iterator<Item = &mut InputFile> {
        let (media, thumbnail, cover) = match self {
            Self::Animation(media) => (Some(&mut media.media), media.thumbnail.as_mut(), None),
            Self::Audio(media) => (Some(&mut media.media), media.thumbnail.as_mut(), None),
            Self::Document(media) => (Some(&mut media.media), media.thumbnail.as_mut(), None),
            Self::LivePhoto(media) => (Some(&mut media.media), Some(&mut media.photo), None),
            Self::Photo(media) => (Some(&mut media.media), None, None),
            Self::Video(media) => {
                (Some(&mut media.media), media.thumbnail.as_mut(), media.cover.as_mut())
            }
            Self::Location(_) | Self::Venue(_) => (None, None, None),
        };
        media.into_iter().chain(thumbnail).chain(cover)
    }
}

impl InputFileLike for InputPollOptionMedia {
    fn copy_into(&self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        for file in self.files() {
            file.copy_into(only_attachments, into);
        }
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        for file in self.files_mut() {
            file.move_into(only_attachments, into);
        }
    }
}

impl InputPollOptionMedia {
    pub(crate) fn files(&self) -> impl Iterator<Item = &InputFile> {
        let (media, thumbnail, cover) = match self {
            Self::Animation(media) => (Some(&media.media), media.thumbnail.as_ref(), None),
            Self::LivePhoto(media) => (Some(&media.media), Some(&media.photo), None),
            Self::Photo(media) => (Some(&media.media), None, None),
            Self::Sticker(media) => (Some(&media.media), None, None),
            Self::Video(media) => {
                (Some(&media.media), media.thumbnail.as_ref(), media.cover.as_ref())
            }
            Self::Link(_) | Self::Location(_) | Self::Venue(_) => (None, None, None),
        };
        media.into_iter().chain(thumbnail).chain(cover)
    }

    pub(crate) fn files_mut(&mut self) -> impl Iterator<Item = &mut InputFile> {
        let (media, thumbnail, cover) = match self {
            Self::Animation(media) => (Some(&mut media.media), media.thumbnail.as_mut(), None),
            Self::LivePhoto(media) => (Some(&mut media.media), Some(&mut media.photo), None),
            Self::Photo(media) => (Some(&mut media.media), None, None),
            Self::Sticker(media) => (Some(&mut media.media), None, None),
            Self::Video(media) => {
                (Some(&mut media.media), media.thumbnail.as_mut(), media.cover.as_mut())
            }
            Self::Link(_) | Self::Location(_) | Self::Venue(_) => (None, None, None),
        };
        media.into_iter().chain(thumbnail).chain(cover)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{InputFile, InputFileLike, InputMediaLocation, InputMediaVideo};

    fn video_media() -> InputPollMedia {
        let mut video = InputMediaVideo::new(InputFile::file_id("1".into()));
        video.thumbnail = Some(InputFile::file_id("2".into()));
        video.cover = Some(InputFile::file_id("3".into()));
        InputPollMedia::Video(video)
    }

    #[test]
    fn poll_media_files_include_thumbnail_and_cover() {
        assert_eq!(video_media().files().count(), 3);
    }

    #[test]
    fn poll_media_input_file_like_traverses_all_attachments() {
        let media = video_media();

        let mut copied = Vec::new();
        media.copy_into(false, &mut |file| copied.push(file));
        assert_eq!(copied.len(), 3);

        let mut media = media;
        let mut moved_count = 0;
        media.move_into(false, &mut |_| moved_count += 1);
        assert_eq!(moved_count, 3);
    }

    #[test]
    fn poll_option_media_location_has_no_files() {
        let media = InputPollOptionMedia::Location(InputMediaLocation {
            latitude: 0.0,
            longitude: 0.0,
            horizontal_accuracy: None,
        });

        assert_eq!(media.files().count(), 0);
    }

    #[test]
    fn poll_media_files_visit_distinct_files_in_field_order() {
        let (m, t, c) = (
            InputFile::file_id("m".into()),
            InputFile::file_id("t".into()),
            InputFile::file_id("c".into()),
        );
        let expected = vec![m.id().to_owned(), t.id().to_owned(), c.id().to_owned()];
        let mut video = InputMediaVideo::new(m);
        video.thumbnail = Some(t);
        video.cover = Some(c);
        let mut media = InputPollMedia::Video(video);
        assert_eq!(media.files().map(|f| f.id().to_owned()).collect::<Vec<_>>(), expected);
        *media.files_mut().nth(2).unwrap() = InputFile::file_id("changed".into());
        let after: Vec<_> = media.files().map(|f| f.id().to_owned()).collect();
        assert_eq!(after[..2], expected[..2]);
        assert_ne!(after[2], expected[2]);
    }

    #[test]
    fn poll_option_media_files_visit_distinct_files_in_field_order() {
        use crate::types::InputMediaSticker;

        let (m, t) = (InputFile::file_id("m".into()), InputFile::file_id("t".into()));
        let expected = vec![m.id().to_owned(), t.id().to_owned()];
        let mut video = InputMediaVideo::new(m);
        video.thumbnail = Some(t);
        let media = InputPollOptionMedia::Video(video);
        assert_eq!(media.files().map(|f| f.id().to_owned()).collect::<Vec<_>>(), expected);

        let sticker_file = InputFile::file_id("s".into());
        let expected = vec![sticker_file.id().to_owned()];
        let sticker =
            InputPollOptionMedia::Sticker(InputMediaSticker { media: sticker_file, emoji: None });
        assert_eq!(sticker.files().map(|f| f.id().to_owned()).collect::<Vec<_>>(), expected);
    }
}
