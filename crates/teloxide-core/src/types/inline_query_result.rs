#![allow(clippy::large_enum_variant)]

use derive_more::From;
use serde::{Deserialize, Serialize};

use crate::types::{
    InlineQueryResultArticle, InlineQueryResultAudio, InlineQueryResultCachedAudio,
    InlineQueryResultCachedDocument, InlineQueryResultCachedGif, InlineQueryResultCachedMpeg4Gif,
    InlineQueryResultCachedPhoto, InlineQueryResultCachedSticker, InlineQueryResultCachedVideo,
    InlineQueryResultCachedVoice, InlineQueryResultContact, InlineQueryResultDocument,
    InlineQueryResultGame, InlineQueryResultGif, InlineQueryResultLocation,
    InlineQueryResultMpeg4Gif, InlineQueryResultPhoto, InlineQueryResultVenue,
    InlineQueryResultVideo, InlineQueryResultVoice, InputFile, InputFileLike, InputMessageContent,
};

/// This object represents one result of an inline query.
///
/// [The official docs](https://core.telegram.org/bots/api#inlinequeryresult).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, From)]
#[serde(tag = "type")]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(from = "raw::InlineQueryResult", into = "raw::InlineQueryResult")]
pub enum InlineQueryResult {
    #[serde(rename = "audio")]
    CachedAudio(InlineQueryResultCachedAudio),
    #[serde(rename = "document")]
    CachedDocument(InlineQueryResultCachedDocument),
    #[serde(rename = "gif")]
    CachedGif(InlineQueryResultCachedGif),
    #[serde(rename = "mpeg4_gif")]
    CachedMpeg4Gif(InlineQueryResultCachedMpeg4Gif),
    #[serde(rename = "photo")]
    CachedPhoto(InlineQueryResultCachedPhoto),
    #[serde(rename = "sticker")]
    CachedSticker(InlineQueryResultCachedSticker),
    #[serde(rename = "video")]
    CachedVideo(InlineQueryResultCachedVideo),
    #[serde(rename = "voice")]
    CachedVoice(InlineQueryResultCachedVoice),

    Article(InlineQueryResultArticle),
    Audio(InlineQueryResultAudio),
    Contact(InlineQueryResultContact),
    Game(InlineQueryResultGame),
    Document(InlineQueryResultDocument),
    Gif(InlineQueryResultGif),
    Location(InlineQueryResultLocation),
    #[serde(rename = "mpeg4_gif")]
    Mpeg4Gif(InlineQueryResultMpeg4Gif),
    Photo(InlineQueryResultPhoto),
    Venue(InlineQueryResultVenue),
    Video(InlineQueryResultVideo),
    Voice(InlineQueryResultVoice),
}

impl InlineQueryResult {
    pub(crate) fn input_message_content_ref(&self) -> Option<&InputMessageContent> {
        match self {
            Self::CachedAudio(value) => value.input_message_content.as_ref(),
            Self::CachedDocument(value) => value.input_message_content.as_ref(),
            Self::CachedGif(value) => value.input_message_content.as_ref(),
            Self::CachedMpeg4Gif(value) => value.input_message_content.as_ref(),
            Self::CachedPhoto(value) => value.input_message_content.as_ref(),
            Self::CachedSticker(value) => value.input_message_content.as_ref(),
            Self::CachedVideo(value) => value.input_message_content.as_ref(),
            Self::CachedVoice(value) => value.input_message_content.as_ref(),
            Self::Article(value) => Some(&value.input_message_content),
            Self::Audio(value) => value.input_message_content.as_ref(),
            Self::Contact(value) => value.input_message_content.as_ref(),
            Self::Game(_) => None,
            Self::Document(value) => value.input_message_content.as_ref(),
            Self::Gif(value) => value.input_message_content.as_ref(),
            Self::Location(value) => value.input_message_content.as_ref(),
            Self::Mpeg4Gif(value) => value.input_message_content.as_ref(),
            Self::Photo(value) => value.input_message_content.as_ref(),
            Self::Venue(value) => value.input_message_content.as_ref(),
            Self::Video(value) => value.input_message_content.as_ref(),
            Self::Voice(value) => value.input_message_content.as_ref(),
        }
    }
}

impl InputFileLike for InlineQueryResult {
    fn copy_into(&self, into: &mut dyn FnMut(InputFile)) {
        match self {
            Self::CachedAudio(v) => v.input_message_content.copy_into(into),
            Self::CachedDocument(v) => v.input_message_content.copy_into(into),
            Self::CachedGif(v) => v.input_message_content.copy_into(into),
            Self::CachedMpeg4Gif(v) => v.input_message_content.copy_into(into),
            Self::CachedPhoto(v) => v.input_message_content.copy_into(into),
            Self::CachedSticker(v) => v.input_message_content.copy_into(into),
            Self::CachedVideo(v) => v.input_message_content.copy_into(into),
            Self::CachedVoice(v) => v.input_message_content.copy_into(into),
            Self::Article(v) => v.input_message_content.copy_into(into),
            Self::Audio(v) => v.input_message_content.copy_into(into),
            Self::Contact(v) => v.input_message_content.copy_into(into),
            Self::Document(v) => v.input_message_content.copy_into(into),
            Self::Gif(v) => v.input_message_content.copy_into(into),
            Self::Location(v) => v.input_message_content.copy_into(into),
            Self::Mpeg4Gif(v) => v.input_message_content.copy_into(into),
            Self::Photo(v) => v.input_message_content.copy_into(into),
            Self::Venue(v) => v.input_message_content.copy_into(into),
            Self::Video(v) => v.input_message_content.copy_into(into),
            Self::Voice(v) => v.input_message_content.copy_into(into),
            Self::Game(_) => {}
        }
    }

    fn move_into(&mut self, into: &mut dyn FnMut(InputFile)) {
        match self {
            Self::CachedAudio(v) => v.input_message_content.move_into(into),
            Self::CachedDocument(v) => v.input_message_content.move_into(into),
            Self::CachedGif(v) => v.input_message_content.move_into(into),
            Self::CachedMpeg4Gif(v) => v.input_message_content.move_into(into),
            Self::CachedPhoto(v) => v.input_message_content.move_into(into),
            Self::CachedSticker(v) => v.input_message_content.move_into(into),
            Self::CachedVideo(v) => v.input_message_content.move_into(into),
            Self::CachedVoice(v) => v.input_message_content.move_into(into),
            Self::Article(v) => v.input_message_content.move_into(into),
            Self::Audio(v) => v.input_message_content.move_into(into),
            Self::Contact(v) => v.input_message_content.move_into(into),
            Self::Document(v) => v.input_message_content.move_into(into),
            Self::Gif(v) => v.input_message_content.move_into(into),
            Self::Location(v) => v.input_message_content.move_into(into),
            Self::Mpeg4Gif(v) => v.input_message_content.move_into(into),
            Self::Photo(v) => v.input_message_content.move_into(into),
            Self::Venue(v) => v.input_message_content.move_into(into),
            Self::Video(v) => v.input_message_content.move_into(into),
            Self::Voice(v) => v.input_message_content.move_into(into),
            Self::Game(_) => {}
        }
    }
}

mod raw {
    use super::*;

    /// Schema-known `InlineQueryResult` fields read with their concrete
    /// types while the discriminator is still unknown, so late `type`/kind
    /// keys decode on any format (JSON, CBOR, RON) without routing genuine
    /// `arbitrary_precision` numbers or literal marker objects through a
    /// generic buffer. Fields not listed here are captured generically.
    const TYPED_FIELDS: &[(&str, crate::types::wire_decode::FieldKind)] = &[
        ("id", crate::types::wire_decode::FieldKind::Str),
        ("title", crate::types::wire_decode::FieldKind::Str),
        ("caption", crate::types::wire_decode::FieldKind::Str),
        ("description", crate::types::wire_decode::FieldKind::Str),
        ("mime_type", crate::types::wire_decode::FieldKind::Str),
        ("thumbnail_url", crate::types::wire_decode::FieldKind::Str),
        ("thumbnail_mime_type", crate::types::wire_decode::FieldKind::Str),
        ("video_url", crate::types::wire_decode::FieldKind::Str),
        ("audio_url", crate::types::wire_decode::FieldKind::Str),
        ("document_url", crate::types::wire_decode::FieldKind::Str),
        ("photo_url", crate::types::wire_decode::FieldKind::Str),
        ("gif_url", crate::types::wire_decode::FieldKind::Str),
        ("voice_url", crate::types::wire_decode::FieldKind::Str),
        ("phone_number", crate::types::wire_decode::FieldKind::Str),
        ("first_name", crate::types::wire_decode::FieldKind::Str),
        ("last_name", crate::types::wire_decode::FieldKind::Str),
        ("vcard", crate::types::wire_decode::FieldKind::Str),
        ("address", crate::types::wire_decode::FieldKind::Str),
        ("foursquare_id", crate::types::wire_decode::FieldKind::Str),
        ("foursquare_type", crate::types::wire_decode::FieldKind::Str),
        ("google_place_id", crate::types::wire_decode::FieldKind::Str),
        ("google_place_type", crate::types::wire_decode::FieldKind::Str),
        ("game_short_name", crate::types::wire_decode::FieldKind::Str),
        ("performer", crate::types::wire_decode::FieldKind::Str),
        ("url", crate::types::wire_decode::FieldKind::Str),
        ("audio_file_id", crate::types::wire_decode::FieldKind::Str),
        ("document_file_id", crate::types::wire_decode::FieldKind::Str),
        ("gif_file_id", crate::types::wire_decode::FieldKind::Str),
        ("mpeg4_file_id", crate::types::wire_decode::FieldKind::Str),
        ("sticker_file_id", crate::types::wire_decode::FieldKind::Str),
        ("photo_file_id", crate::types::wire_decode::FieldKind::Str),
        ("video_file_id", crate::types::wire_decode::FieldKind::Str),
        ("voice_file_id", crate::types::wire_decode::FieldKind::Str),
        ("latitude", crate::types::wire_decode::FieldKind::F64),
        ("longitude", crate::types::wire_decode::FieldKind::F64),
        ("horizontal_accuracy", crate::types::wire_decode::FieldKind::F64Optional),
        ("thumbnail_width", crate::types::wire_decode::FieldKind::U32),
        ("thumbnail_height", crate::types::wire_decode::FieldKind::U32),
        ("gif_width", crate::types::wire_decode::FieldKind::U32),
        ("gif_height", crate::types::wire_decode::FieldKind::U32),
        ("photo_width", crate::types::wire_decode::FieldKind::U32),
        ("photo_height", crate::types::wire_decode::FieldKind::U32),
        ("video_width", crate::types::wire_decode::FieldKind::U32),
        ("video_height", crate::types::wire_decode::FieldKind::U32),
        ("proximity_alert_radius", crate::types::wire_decode::FieldKind::U32),
        ("heading", crate::types::wire_decode::FieldKind::U32),
        ("live_period", crate::types::wire_decode::FieldKind::U32),
        ("gif_duration", crate::types::wire_decode::FieldKind::U32),
        ("video_duration", crate::types::wire_decode::FieldKind::U32),
        ("voice_duration", crate::types::wire_decode::FieldKind::U32),
        ("audio_duration", crate::types::wire_decode::FieldKind::U32),
        ("show_caption_above_media", crate::types::wire_decode::FieldKind::Bool),
        ("input_message_content", crate::types::wire_decode::FieldKind::Content),
        ("caption_entities", crate::types::wire_decode::FieldKind::Entities),
    ];

    // The tag selects a family; the field discriminator selects the cached or
    // non-cached member of that family. The discriminator is read before the
    // payload wherever it occurs, so rich content is not routed through an
    // untagged `Content` buffer.
    macro_rules! inline_query_kind {
        (
            $(#[$meta:meta])*
            $vis:vis enum $kind:ident {
                $cached:ident($cached_ty:ty) => $cached_key:literal,
                $non_cached:ident($non_cached_ty:ty) => $non_cached_key:literal,
            }
        ) => {
            $(#[$meta])*
            #[derive(Serialize)]
            #[serde(untagged)]
            $vis enum $kind {
                $cached($cached_ty),
                $non_cached($non_cached_ty),
            }

            impl<'de> ::serde::Deserialize<'de> for $kind {
                fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
                where
                    D: ::serde::Deserializer<'de>,
                {
                    struct Kind {
                        human_readable: bool,
                    }

                    impl<'de> ::serde::de::Visitor<'de> for Kind {
                        type Value = $kind;

                        fn expecting(
                            &self,
                            formatter: &mut ::std::fmt::Formatter<'_>,
                        ) -> ::std::fmt::Result {
                            formatter.write_str(concat!(
                                "an inline query result with `",
                                $cached_key,
                                "` or `",
                                $non_cached_key,
                                "`",
                            ))
                        }

                        fn visit_map<A>(
                            self,
                            mut map: A,
                        ) -> ::std::result::Result<$kind, A::Error>
                        where
                            A: ::serde::de::MapAccess<'de>,
                        {
                            let human_readable = self.human_readable;
                            let Some(first_key) =
                                map.next_key::<$crate::types::wire_decode::Key<'de>>()?
                            else {
                                return ::std::result::Result::Err(
                                    <A::Error as ::serde::de::Error>::custom(concat!(
                                        "expected `",
                                        $cached_key,
                                        "` or `",
                                        $non_cached_key,
                                        "`",
                                    )),
                                );
                            };
                            match $crate::types::wire_decode::buffer_until_any_key(
                                first_key,
                                map,
                                &[$cached_key, $non_cached_key],
                                $crate::types::wire_decode::CaptureStrategy::TypedFields(
                                    TYPED_FIELDS,
                                ),
                            )? {
                                $crate::types::wire_decode::BufferedKind::Stream {
                                    key,
                                    mut fields,
                                } => {
                                    let forbidden: &'static [&'static str] = if key
                                        .as_str()
                                        == $cached_key
                                    {
                                        &[$non_cached_key]
                                    } else {
                                        &[$cached_key]
                                    };
                                    fields.set_forbidden(forbidden);
                                    let fields =
                                        $crate::types::wire_decode::TaggedMapDeserializer::new(
                                            fields,
                                            human_readable,
                                        );
                                    if key.as_str() == $cached_key {
                                        <$cached_ty as ::serde::Deserialize>::deserialize(fields)
                                            .map($kind::$cached)
                                    } else {
                                        <$non_cached_ty as ::serde::Deserialize>::deserialize(
                                            fields,
                                        )
                                        .map($kind::$non_cached)
                                    }
                                }
                                $crate::types::wire_decode::BufferedKind::Rebuild {
                                    key,
                                    object,
                                } => {
                                    let decoded = if key == $cached_key {
                                        object
                                            .deserialize::<$cached_ty>()
                                            .map($kind::$cached)
                                    } else {
                                        object
                                            .deserialize::<$non_cached_ty>()
                                            .map($kind::$non_cached)
                                    };
                                    decoded.map_err(<A::Error as ::serde::de::Error>::custom)
                                }
                            }
                        }
                    }

                    let human_readable = deserializer.is_human_readable();
                    deserializer.deserialize_any(Kind { human_readable })
                }
            }
        };
    }

    inline_query_kind! {
        #[cfg_attr(test, derive(schemars::JsonSchema))]
        pub(super) enum AudioKind {
            Cached(InlineQueryResultCachedAudio) => "audio_file_id",
            NonCached(InlineQueryResultAudio) => "audio_url",
        }
    }

    inline_query_kind! {
        #[cfg_attr(test, derive(schemars::JsonSchema))]
        pub(super) enum DocumentKind {
            Cached(InlineQueryResultCachedDocument) => "document_file_id",
            NonCached(InlineQueryResultDocument) => "document_url",
        }
    }

    inline_query_kind! {
        #[cfg_attr(test, derive(schemars::JsonSchema))]
        pub(super) enum GifKind {
            Cached(InlineQueryResultCachedGif) => "gif_file_id",
            NonCached(InlineQueryResultGif) => "gif_url",
        }
    }

    inline_query_kind! {
        #[cfg_attr(test, derive(schemars::JsonSchema))]
        pub(super) enum Mpeg4GifKind {
            Cached(InlineQueryResultCachedMpeg4Gif) => "mpeg4_file_id",
            NonCached(InlineQueryResultMpeg4Gif) => "mpeg4_url",
        }
    }

    inline_query_kind! {
        #[cfg_attr(test, derive(schemars::JsonSchema))]
        pub(super) enum PhotoKind {
            Cached(InlineQueryResultCachedPhoto) => "photo_file_id",
            NonCached(InlineQueryResultPhoto) => "photo_url",
        }
    }

    inline_query_kind! {
        #[cfg_attr(test, derive(schemars::JsonSchema))]
        pub(super) enum VideoKind {
            Cached(InlineQueryResultCachedVideo) => "video_file_id",
            NonCached(InlineQueryResultVideo) => "video_url",
        }
    }

    inline_query_kind! {
        #[cfg_attr(test, derive(schemars::JsonSchema))]
        pub(super) enum VoiceKind {
            Cached(InlineQueryResultCachedVoice) => "voice_file_id",
            NonCached(InlineQueryResultVoice) => "voice_url",
        }
    }

    tagged_wire! {
        #[derive(Serialize)]
        #[cfg_attr(test, derive(schemars::JsonSchema))]
        #[serde(tag = "type")]
        #[serde(rename_all = "snake_case")]
        pub(super) enum InlineQueryResult {
            // Types which have a cached and non-cached variant must be listed here
            Audio(AudioKind) => "audio",
            Document(DocumentKind) => "document",
            Gif(GifKind) => "gif",
            #[serde(rename = "mpeg4_gif")]
            Mpeg4Gif(Mpeg4GifKind) => "mpeg4_gif",
            Photo(PhotoKind) => "photo",
            Video(VideoKind) => "video",
            Voice(VoiceKind) => "voice",

            // Types which have only a cached variant must be listed here
            #[serde(rename = "sticker")]
            CachedSticker(InlineQueryResultCachedSticker) => "sticker",

            // Types which have only a non-cached variant must be listed here
            Article(InlineQueryResultArticle) => "article",
            Contact(InlineQueryResultContact) => "contact",
            Game(InlineQueryResultGame) => "game",
            Location(InlineQueryResultLocation) => "location",
            Venue(InlineQueryResultVenue) => "venue",
        },
        crate::types::wire_decode::CaptureStrategy::TypedFields(TYPED_FIELDS)
    }

    impl From<InlineQueryResult> for super::InlineQueryResult {
        fn from(raw: InlineQueryResult) -> Self {
            match raw {
                InlineQueryResult::Audio(AudioKind::Cached(audio)) => {
                    super::InlineQueryResult::CachedAudio(audio)
                }
                InlineQueryResult::Audio(AudioKind::NonCached(audio)) => {
                    super::InlineQueryResult::Audio(audio)
                }
                InlineQueryResult::Document(DocumentKind::Cached(document)) => {
                    super::InlineQueryResult::CachedDocument(document)
                }
                InlineQueryResult::Document(DocumentKind::NonCached(document)) => {
                    super::InlineQueryResult::Document(document)
                }
                InlineQueryResult::Gif(GifKind::Cached(gif)) => {
                    super::InlineQueryResult::CachedGif(gif)
                }
                InlineQueryResult::Gif(GifKind::NonCached(gif)) => {
                    super::InlineQueryResult::Gif(gif)
                }
                InlineQueryResult::Mpeg4Gif(Mpeg4GifKind::Cached(gif)) => {
                    super::InlineQueryResult::CachedMpeg4Gif(gif)
                }
                InlineQueryResult::Mpeg4Gif(Mpeg4GifKind::NonCached(gif)) => {
                    super::InlineQueryResult::Mpeg4Gif(gif)
                }
                InlineQueryResult::Photo(PhotoKind::Cached(photo)) => {
                    super::InlineQueryResult::CachedPhoto(photo)
                }
                InlineQueryResult::Photo(PhotoKind::NonCached(photo)) => {
                    super::InlineQueryResult::Photo(photo)
                }
                InlineQueryResult::Video(VideoKind::Cached(video)) => {
                    super::InlineQueryResult::CachedVideo(video)
                }
                InlineQueryResult::Video(VideoKind::NonCached(video)) => {
                    super::InlineQueryResult::Video(video)
                }
                InlineQueryResult::Voice(VoiceKind::Cached(voice)) => {
                    super::InlineQueryResult::CachedVoice(voice)
                }
                InlineQueryResult::Voice(VoiceKind::NonCached(voice)) => {
                    super::InlineQueryResult::Voice(voice)
                }

                InlineQueryResult::CachedSticker(sticker) => {
                    super::InlineQueryResult::CachedSticker(sticker)
                }

                InlineQueryResult::Article(article) => super::InlineQueryResult::Article(article),
                InlineQueryResult::Contact(contact) => super::InlineQueryResult::Contact(contact),
                InlineQueryResult::Game(game) => super::InlineQueryResult::Game(game),
                InlineQueryResult::Location(location) => {
                    super::InlineQueryResult::Location(location)
                }
                InlineQueryResult::Venue(venue) => super::InlineQueryResult::Venue(venue),
            }
        }
    }

    impl From<super::InlineQueryResult> for InlineQueryResult {
        fn from(raw: super::InlineQueryResult) -> Self {
            match raw {
                super::InlineQueryResult::CachedAudio(audio) => {
                    InlineQueryResult::Audio(AudioKind::Cached(audio))
                }
                super::InlineQueryResult::Audio(audio) => {
                    InlineQueryResult::Audio(AudioKind::NonCached(audio))
                }
                super::InlineQueryResult::CachedDocument(document) => {
                    InlineQueryResult::Document(DocumentKind::Cached(document))
                }
                super::InlineQueryResult::Document(document) => {
                    InlineQueryResult::Document(DocumentKind::NonCached(document))
                }
                super::InlineQueryResult::CachedGif(gif) => {
                    InlineQueryResult::Gif(GifKind::Cached(gif))
                }
                super::InlineQueryResult::Gif(gif) => {
                    InlineQueryResult::Gif(GifKind::NonCached(gif))
                }
                super::InlineQueryResult::CachedMpeg4Gif(gif) => {
                    InlineQueryResult::Mpeg4Gif(Mpeg4GifKind::Cached(gif))
                }
                super::InlineQueryResult::Mpeg4Gif(gif) => {
                    InlineQueryResult::Mpeg4Gif(Mpeg4GifKind::NonCached(gif))
                }
                super::InlineQueryResult::CachedPhoto(photo) => {
                    InlineQueryResult::Photo(PhotoKind::Cached(photo))
                }
                super::InlineQueryResult::Photo(photo) => {
                    InlineQueryResult::Photo(PhotoKind::NonCached(photo))
                }
                super::InlineQueryResult::CachedVideo(video) => {
                    InlineQueryResult::Video(VideoKind::Cached(video))
                }
                super::InlineQueryResult::Video(video) => {
                    InlineQueryResult::Video(VideoKind::NonCached(video))
                }
                super::InlineQueryResult::CachedVoice(voice) => {
                    InlineQueryResult::Voice(VoiceKind::Cached(voice))
                }
                super::InlineQueryResult::Voice(voice) => {
                    InlineQueryResult::Voice(VoiceKind::NonCached(voice))
                }

                super::InlineQueryResult::CachedSticker(sticker) => {
                    InlineQueryResult::CachedSticker(sticker)
                }

                super::InlineQueryResult::Article(article) => InlineQueryResult::Article(article),
                super::InlineQueryResult::Contact(contact) => InlineQueryResult::Contact(contact),
                super::InlineQueryResult::Game(game) => InlineQueryResult::Game(game),
                super::InlineQueryResult::Location(location) => {
                    InlineQueryResult::Location(location)
                }
                super::InlineQueryResult::Venue(venue) => InlineQueryResult::Venue(venue),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::types::{
        inline_keyboard_markup::InlineKeyboardMarkup, parse_mode::ParseMode, InlineQueryResult,
        InlineQueryResultArticle, InlineQueryResultAudio, InlineQueryResultCachedAudio,
        InlineQueryResultCachedDocument, InlineQueryResultCachedGif,
        InlineQueryResultCachedMpeg4Gif, InlineQueryResultCachedPhoto,
        InlineQueryResultCachedSticker, InlineQueryResultCachedVideo, InlineQueryResultCachedVoice,
        InlineQueryResultContact, InlineQueryResultDocument, InlineQueryResultGame,
        InlineQueryResultGif, InlineQueryResultLocation, InlineQueryResultMpeg4Gif,
        InlineQueryResultPhoto, InlineQueryResultVenue, InlineQueryResultVideo,
        InlineQueryResultVoice, InputFile, InputMediaPhoto, InputMessageContent,
        InputMessageContentLocation, InputMessageContentText, InputRichBlock, InputRichBlockPhoto,
        InputRichMessage, InputRichMessageContent, LinkPreviewOptions, Seconds,
    };

    use mime::Mime;
    use std::str::FromStr as _;
    use url::Url;

    #[test]
    fn rich_input_message_content_rejects_unresolved_upload() {
        let result = InlineQueryResult::Article(InlineQueryResultArticle::new(
            "rich",
            "Rich",
            InputMessageContent::Rich(InputRichMessageContent::new(InputRichMessage::blocks([
                InputRichBlock::Photo(InputRichBlockPhoto {
                    photo: InputMediaPhoto::new(InputFile::memory("photo")),
                    caption: None,
                }),
            ]))),
        ));
        let json = serde_json::to_value(result).unwrap();
        assert!(serde_json::from_value::<InlineQueryResult>(json).is_err());
    }

    #[test]
    fn rich_input_message_content_accepts_previously_uploaded_file() {
        let mut wire = serde_json::json!({
            "type": "article",
            "id": "rich",
            "title": "Rich",
            "input_message_content": {
                "rich_message": {
                    "blocks": [{"type": "photo", "photo": {"media": "existing-photo-id"}}]
                }
            }
        });
        let result: InlineQueryResult = serde_json::from_value(wire.clone()).unwrap();
        // Existing output writes an absent block caption as null.
        wire["input_message_content"]["rich_message"]["blocks"][0]["caption"] =
            serde_json::Value::Null;
        assert_eq!(serde_json::to_value(result).unwrap(), wire);
    }

    #[test]
    fn cached_audio_min() {
        let structure = InlineQueryResult::CachedAudio(InlineQueryResultCachedAudio {
            id: String::from("id"),
            audio_file_id: "audio_file_id".into(),
            caption: None,
            parse_mode: None,
            caption_entities: None,
            reply_markup: None,
            input_message_content: None,
        });

        let expected_json = r#"{"type":"audio","id":"id","audio_file_id":"audio_file_id"}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn cached_audio_full() {
        let structure = InlineQueryResult::CachedAudio(InlineQueryResultCachedAudio {
            id: String::from("id"),
            audio_file_id: "audio_file_id".into(),
            caption: Some(String::from("caption")),
            parse_mode: Some(ParseMode::Html),
            reply_markup: Some(InlineKeyboardMarkup::default()),
            input_message_content: Some(InputMessageContent::Text(InputMessageContentText {
                message_text: String::from("message_text"),
                parse_mode: Some(ParseMode::MarkdownV2),
                entities: None,
                link_preview_options: Some(LinkPreviewOptions {
                    is_disabled: true,
                    url: None,
                    prefer_small_media: false,
                    prefer_large_media: false,
                    show_above_text: false,
                }),
            })),
            caption_entities: None,
        });

        let expected_json = r#"{"type":"audio","id":"id","audio_file_id":"audio_file_id","caption":"caption","parse_mode":"HTML","reply_markup":{"inline_keyboard":[]},"input_message_content":{"message_text":"message_text","parse_mode":"MarkdownV2","link_preview_options":{"is_disabled":true}}}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn audio_min() {
        let structure = InlineQueryResult::Audio(InlineQueryResultAudio {
            id: String::from("id"),
            audio_url: reqwest::Url::parse("http://audio_url/").unwrap(),
            title: String::from("title"),
            caption: None,
            parse_mode: None,
            caption_entities: None,
            performer: None,
            audio_duration: None,
            reply_markup: None,
            input_message_content: None,
        });

        let expected_json =
            r#"{"type":"audio","id":"id","audio_url":"http://audio_url/","title":"title"}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn audio_full() {
        let structure = InlineQueryResult::Audio(InlineQueryResultAudio {
            id: String::from("id"),
            audio_url: reqwest::Url::parse("http://audio_url/").unwrap(),
            title: String::from("title"),
            caption: Some(String::from("caption")),
            parse_mode: Some(ParseMode::Html),
            reply_markup: Some(InlineKeyboardMarkup::default()),
            input_message_content: Some(InputMessageContent::Text(InputMessageContentText {
                message_text: String::from("message_text"),
                parse_mode: Some(ParseMode::MarkdownV2),
                entities: None,
                link_preview_options: Some(LinkPreviewOptions {
                    is_disabled: true,
                    url: None,
                    prefer_small_media: false,
                    prefer_large_media: false,
                    show_above_text: false,
                }),
            })),
            caption_entities: None,
            performer: Some(String::from("performer")),
            audio_duration: Some(Seconds::from_seconds(1)),
        });

        let expected_json = r#"{"type":"audio","id":"id","audio_url":"http://audio_url/","title":"title","caption":"caption","parse_mode":"HTML","performer":"performer","audio_duration":1,"reply_markup":{"inline_keyboard":[]},"input_message_content":{"message_text":"message_text","parse_mode":"MarkdownV2","link_preview_options":{"is_disabled":true}}}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn cached_document_min() {
        let structure = InlineQueryResult::CachedDocument(InlineQueryResultCachedDocument {
            id: String::from("id"),
            title: String::from("title"),
            document_file_id: "document_file_id".into(),
            description: None,
            caption: None,
            parse_mode: None,
            caption_entities: None,
            reply_markup: None,
            input_message_content: None,
        });

        let expected_json = r#"{"type":"document","id":"id","title":"title","document_file_id":"document_file_id"}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn cached_document_full() {
        let structure = InlineQueryResult::CachedDocument(InlineQueryResultCachedDocument {
            id: String::from("id"),
            title: String::from("title"),
            document_file_id: "document_file_id".into(),
            description: Some(String::from("description")),
            caption: Some(String::from("caption")),
            parse_mode: Some(ParseMode::Html),
            reply_markup: Some(InlineKeyboardMarkup::default()),
            input_message_content: Some(InputMessageContent::Text(InputMessageContentText {
                message_text: String::from("message_text"),
                parse_mode: Some(ParseMode::MarkdownV2),
                entities: None,
                link_preview_options: Some(LinkPreviewOptions {
                    is_disabled: true,
                    url: None,
                    prefer_small_media: false,
                    prefer_large_media: false,
                    show_above_text: false,
                }),
            })),
            caption_entities: None,
        });

        let expected_json = r#"{"type":"document","id":"id","title":"title","document_file_id":"document_file_id","description":"description","caption":"caption","parse_mode":"HTML","reply_markup":{"inline_keyboard":[]},"input_message_content":{"message_text":"message_text","parse_mode":"MarkdownV2","link_preview_options":{"is_disabled":true}}}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn document_min() {
        let structure = InlineQueryResult::Document(InlineQueryResultDocument {
            id: String::from("id"),
            title: String::from("title"),
            caption: None,
            parse_mode: None,
            caption_entities: None,
            document_url: reqwest::Url::parse("http://document_url/").unwrap(),
            mime_type: Mime::from_str("application/pdf").unwrap(),
            description: None,
            reply_markup: None,
            input_message_content: None,
            thumbnail_url: None,
            thumbnail_width: None,
            thumbnail_height: None,
        });

        let expected_json = r#"{"type":"document","id":"id","title":"title","document_url":"http://document_url/","mime_type":"application/pdf"}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn document_full() {
        let structure = InlineQueryResult::Document(InlineQueryResultDocument {
            id: String::from("id"),
            title: String::from("title"),
            caption: Some(String::from("caption")),
            parse_mode: Some(ParseMode::Html),
            caption_entities: None,
            document_url: reqwest::Url::parse("http://document_url/").unwrap(),
            mime_type: Mime::from_str("application/pdf").unwrap(),
            description: Some(String::from("description")),
            reply_markup: Some(InlineKeyboardMarkup::default()),
            input_message_content: Some(InputMessageContent::Text(InputMessageContentText {
                message_text: String::from("message_text"),
                parse_mode: Some(ParseMode::MarkdownV2),
                entities: None,
                link_preview_options: Some(LinkPreviewOptions {
                    is_disabled: true,
                    url: None,
                    prefer_small_media: false,
                    prefer_large_media: false,
                    show_above_text: false,
                }),
            })),
            thumbnail_url: Some(reqwest::Url::parse("http://thumb_url/").unwrap()),
            thumbnail_width: Some(1),
            thumbnail_height: Some(1),
        });

        let expected_json = r#"{"type":"document","id":"id","title":"title","caption":"caption","parse_mode":"HTML","document_url":"http://document_url/","mime_type":"application/pdf","description":"description","reply_markup":{"inline_keyboard":[]},"input_message_content":{"message_text":"message_text","parse_mode":"MarkdownV2","link_preview_options":{"is_disabled":true}},"thumbnail_url":"http://thumb_url/","thumbnail_width":1,"thumbnail_height":1}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn cached_gif_min() {
        let structure = InlineQueryResult::CachedGif(InlineQueryResultCachedGif {
            id: String::from("id"),
            gif_file_id: "gif_file_id".into(),
            title: None,
            caption: None,
            parse_mode: None,
            caption_entities: None,
            show_caption_above_media: false,
            reply_markup: None,
            input_message_content: None,
        });

        let expected_json = r#"{"type":"gif","id":"id","gif_file_id":"gif_file_id"}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn cached_gif_full() {
        let structure = InlineQueryResult::CachedGif(InlineQueryResultCachedGif {
            id: String::from("id"),
            gif_file_id: "gif_file_id".into(),
            title: Some(String::from("title")),
            caption: Some(String::from("caption")),
            parse_mode: Some(ParseMode::Html),
            caption_entities: None,
            show_caption_above_media: false,
            reply_markup: Some(InlineKeyboardMarkup::default()),
            input_message_content: Some(InputMessageContent::Text(InputMessageContentText {
                message_text: String::from("message_text"),
                parse_mode: Some(ParseMode::MarkdownV2),
                entities: None,
                link_preview_options: Some(LinkPreviewOptions {
                    is_disabled: true,
                    url: None,
                    prefer_small_media: false,
                    prefer_large_media: false,
                    show_above_text: false,
                }),
            })),
        });

        let expected_json = r#"{"type":"gif","id":"id","gif_file_id":"gif_file_id","title":"title","caption":"caption","parse_mode":"HTML","reply_markup":{"inline_keyboard":[]},"input_message_content":{"message_text":"message_text","parse_mode":"MarkdownV2","link_preview_options":{"is_disabled":true}}}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn gif_min() {
        let structure = InlineQueryResult::Gif(InlineQueryResultGif {
            id: String::from("id"),
            gif_url: Url::parse("http://gif_url/").unwrap(),
            gif_width: None,
            gif_height: None,
            gif_duration: None,
            thumbnail_url: Url::parse("http://thumb_url/").unwrap(),
            thumbnail_mime_type: None,
            title: None,
            caption: None,
            parse_mode: None,
            caption_entities: None,
            show_caption_above_media: false,
            reply_markup: None,
            input_message_content: None,
        });

        let expected_json = r#"{"type":"gif","id":"id","gif_url":"http://gif_url/","thumbnail_url":"http://thumb_url/"}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn gif_full() {
        let structure = InlineQueryResult::Gif(InlineQueryResultGif {
            id: String::from("id"),
            gif_url: Url::parse("http://gif_url/").unwrap(),
            gif_width: Some(1),
            gif_height: Some(1),
            gif_duration: Some(Seconds::from_seconds(1)),
            thumbnail_url: Url::parse("http://thumb_url/").unwrap(),
            thumbnail_mime_type: None,
            title: Some(String::from("title")),
            caption: Some(String::from("caption")),
            parse_mode: Some(ParseMode::Html),
            caption_entities: None,
            show_caption_above_media: false,
            reply_markup: Some(InlineKeyboardMarkup::default()),
            input_message_content: Some(InputMessageContent::Text(InputMessageContentText {
                message_text: String::from("message_text"),
                parse_mode: Some(ParseMode::MarkdownV2),
                entities: None,
                link_preview_options: Some(LinkPreviewOptions {
                    is_disabled: true,
                    url: None,
                    prefer_small_media: false,
                    prefer_large_media: false,
                    show_above_text: false,
                }),
            })),
        });

        let expected_json = r#"{"type":"gif","id":"id","gif_url":"http://gif_url/","gif_width":1,"gif_height":1,"gif_duration":1,"thumbnail_url":"http://thumb_url/","title":"title","caption":"caption","parse_mode":"HTML","reply_markup":{"inline_keyboard":[]},"input_message_content":{"message_text":"message_text","parse_mode":"MarkdownV2","link_preview_options":{"is_disabled":true}}}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn cached_mpeg4_gif_min() {
        let structure = InlineQueryResult::CachedMpeg4Gif(InlineQueryResultCachedMpeg4Gif {
            id: String::from("id"),
            mpeg4_file_id: "mpeg4_file_id".into(),
            title: None,
            caption: None,
            parse_mode: None,
            caption_entities: None,
            show_caption_above_media: false,
            reply_markup: None,
            input_message_content: None,
        });

        let expected_json = r#"{"type":"mpeg4_gif","id":"id","mpeg4_file_id":"mpeg4_file_id"}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn cached_mpeg4_gif_full() {
        let structure = InlineQueryResult::CachedMpeg4Gif(InlineQueryResultCachedMpeg4Gif {
            id: String::from("id"),
            mpeg4_file_id: "mpeg4_file_id".into(),
            title: Some(String::from("title")),
            caption: Some(String::from("caption")),
            parse_mode: Some(ParseMode::Html),
            caption_entities: None,
            show_caption_above_media: false,
            reply_markup: Some(InlineKeyboardMarkup::default()),
            input_message_content: Some(InputMessageContent::Text(InputMessageContentText {
                message_text: String::from("message_text"),
                parse_mode: Some(ParseMode::MarkdownV2),
                entities: None,
                link_preview_options: Some(LinkPreviewOptions {
                    is_disabled: true,
                    url: None,
                    prefer_small_media: false,
                    prefer_large_media: false,
                    show_above_text: false,
                }),
            })),
        });

        let expected_json = r#"{"type":"mpeg4_gif","id":"id","mpeg4_file_id":"mpeg4_file_id","title":"title","caption":"caption","parse_mode":"HTML","reply_markup":{"inline_keyboard":[]},"input_message_content":{"message_text":"message_text","parse_mode":"MarkdownV2","link_preview_options":{"is_disabled":true}}}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn mpeg4_gif_min() {
        let structure = InlineQueryResult::Mpeg4Gif(InlineQueryResultMpeg4Gif {
            id: String::from("id"),
            mpeg4_url: Url::parse("http://mpeg4_url/").unwrap(),
            mpeg4_width: None,
            mpeg4_height: None,
            mpeg4_duration: None,
            thumbnail_url: Url::parse("http://thumb_url/").unwrap(),
            thumbnail_mime_type: None,
            title: None,
            caption: None,
            parse_mode: None,
            caption_entities: None,
            show_caption_above_media: false,
            reply_markup: None,
            input_message_content: None,
        });

        let expected_json = r#"{"type":"mpeg4_gif","id":"id","mpeg4_url":"http://mpeg4_url/","thumbnail_url":"http://thumb_url/"}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn mpeg4_gif_full() {
        let structure = InlineQueryResult::Mpeg4Gif(InlineQueryResultMpeg4Gif {
            id: String::from("id"),
            mpeg4_url: Url::parse("http://mpeg4_url/").unwrap(),
            mpeg4_width: Some(1),
            mpeg4_height: Some(1),
            mpeg4_duration: Some(Seconds::from_seconds(1)),
            thumbnail_url: Url::parse("http://thumb_url/").unwrap(),
            thumbnail_mime_type: None,
            title: Some(String::from("title")),
            caption: Some(String::from("caption")),
            parse_mode: Some(ParseMode::Html),
            caption_entities: None,
            show_caption_above_media: false,
            reply_markup: Some(InlineKeyboardMarkup::default()),
            input_message_content: Some(InputMessageContent::Text(InputMessageContentText {
                message_text: String::from("message_text"),
                parse_mode: Some(ParseMode::MarkdownV2),
                entities: None,
                link_preview_options: Some(LinkPreviewOptions {
                    is_disabled: true,
                    url: None,
                    prefer_small_media: false,
                    prefer_large_media: false,
                    show_above_text: false,
                }),
            })),
        });

        let expected_json = r#"{"type":"mpeg4_gif","id":"id","mpeg4_url":"http://mpeg4_url/","mpeg4_width":1,"mpeg4_height":1,"mpeg4_duration":1,"thumbnail_url":"http://thumb_url/","title":"title","caption":"caption","parse_mode":"HTML","reply_markup":{"inline_keyboard":[]},"input_message_content":{"message_text":"message_text","parse_mode":"MarkdownV2","link_preview_options":{"is_disabled":true}}}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn cached_photo_min() {
        let structure = InlineQueryResult::CachedPhoto(InlineQueryResultCachedPhoto {
            id: String::from("id"),
            photo_file_id: "photo_file_id".into(),
            title: None,
            description: None,
            caption: None,
            parse_mode: None,
            caption_entities: None,
            show_caption_above_media: false,
            reply_markup: None,
            input_message_content: None,
        });

        let expected_json = r#"{"type":"photo","id":"id","photo_file_id":"photo_file_id"}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn cached_photo_full() {
        let structure = InlineQueryResult::CachedPhoto(InlineQueryResultCachedPhoto {
            id: String::from("id"),
            photo_file_id: "photo_file_id".into(),
            title: Some(String::from("title")),
            description: Some(String::from("description")),
            caption: Some(String::from("caption")),
            parse_mode: Some(ParseMode::Html),
            caption_entities: None,
            show_caption_above_media: false,
            reply_markup: Some(InlineKeyboardMarkup::default()),
            input_message_content: Some(InputMessageContent::Text(InputMessageContentText {
                message_text: String::from("message_text"),
                parse_mode: Some(ParseMode::MarkdownV2),
                entities: None,
                link_preview_options: Some(LinkPreviewOptions {
                    is_disabled: true,
                    url: None,
                    prefer_small_media: false,
                    prefer_large_media: false,
                    show_above_text: false,
                }),
            })),
        });

        let expected_json = r#"{"type":"photo","id":"id","photo_file_id":"photo_file_id","title":"title","description":"description","caption":"caption","parse_mode":"HTML","reply_markup":{"inline_keyboard":[]},"input_message_content":{"message_text":"message_text","parse_mode":"MarkdownV2","link_preview_options":{"is_disabled":true}}}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn photo_min() {
        let structure = InlineQueryResult::Photo(InlineQueryResultPhoto {
            id: String::from("id"),
            photo_url: Url::parse("http://photo_url/").unwrap(),
            thumbnail_url: Url::parse("http://thumb_url/").unwrap(),
            photo_width: None,
            photo_height: None,
            title: None,
            description: None,
            caption: None,
            parse_mode: None,
            caption_entities: None,
            show_caption_above_media: false,
            reply_markup: None,
            input_message_content: None,
        });

        let expected_json = r#"{"type":"photo","id":"id","photo_url":"http://photo_url/","thumbnail_url":"http://thumb_url/"}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn photo_full() {
        let structure = InlineQueryResult::Photo(InlineQueryResultPhoto {
            id: String::from("id"),
            photo_url: Url::parse("http://photo_url/").unwrap(),
            thumbnail_url: Url::parse("http://thumb_url/").unwrap(),
            photo_width: Some(1),
            photo_height: Some(1),
            title: Some(String::from("title")),
            description: Some(String::from("description")),
            caption: Some(String::from("caption")),
            parse_mode: Some(ParseMode::Html),
            caption_entities: None,
            show_caption_above_media: false,
            reply_markup: Some(InlineKeyboardMarkup::default()),
            input_message_content: Some(InputMessageContent::Text(InputMessageContentText {
                message_text: String::from("message_text"),
                parse_mode: Some(ParseMode::MarkdownV2),
                entities: None,
                link_preview_options: Some(LinkPreviewOptions {
                    is_disabled: true,
                    url: None,
                    prefer_small_media: false,
                    prefer_large_media: false,
                    show_above_text: false,
                }),
            })),
        });

        let expected_json = r#"{"type":"photo","id":"id","photo_url":"http://photo_url/","thumbnail_url":"http://thumb_url/","photo_width":1,"photo_height":1,"title":"title","description":"description","caption":"caption","parse_mode":"HTML","reply_markup":{"inline_keyboard":[]},"input_message_content":{"message_text":"message_text","parse_mode":"MarkdownV2","link_preview_options":{"is_disabled":true}}}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn cached_sticker_min() {
        let structure = InlineQueryResult::CachedSticker(InlineQueryResultCachedSticker {
            id: String::from("id"),
            sticker_file_id: "sticker_file_id".into(),
            reply_markup: None,
            input_message_content: None,
        });

        let expected_json = r#"{"type":"sticker","id":"id","sticker_file_id":"sticker_file_id"}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn cached_sticker_full() {
        let structure = InlineQueryResult::CachedSticker(InlineQueryResultCachedSticker {
            id: String::from("id"),
            sticker_file_id: "sticker_file_id".into(),
            reply_markup: Some(InlineKeyboardMarkup::default()),
            input_message_content: Some(InputMessageContent::Text(InputMessageContentText {
                message_text: String::from("message_text"),
                entities: None,
                parse_mode: Some(ParseMode::MarkdownV2),
                link_preview_options: Some(LinkPreviewOptions {
                    is_disabled: true,
                    url: None,
                    prefer_small_media: false,
                    prefer_large_media: false,
                    show_above_text: false,
                }),
            })),
        });

        let expected_json = r#"{"type":"sticker","id":"id","sticker_file_id":"sticker_file_id","reply_markup":{"inline_keyboard":[]},"input_message_content":{"message_text":"message_text","parse_mode":"MarkdownV2","link_preview_options":{"is_disabled":true}}}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn cached_video_min() {
        let structure = InlineQueryResult::CachedVideo(InlineQueryResultCachedVideo {
            id: String::from("id"),
            video_file_id: "video_file_id".into(),
            title: String::from("title"),
            description: None,
            caption: None,
            parse_mode: None,
            caption_entities: None,
            show_caption_above_media: false,
            reply_markup: None,
            input_message_content: None,
        });

        let expected_json =
            r#"{"type":"video","id":"id","video_file_id":"video_file_id","title":"title"}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn cached_video_full() {
        let structure = InlineQueryResult::CachedVideo(InlineQueryResultCachedVideo {
            id: String::from("id"),
            video_file_id: "video_file_id".into(),
            title: String::from("title"),
            description: Some(String::from("description")),
            caption: Some(String::from("caption")),
            parse_mode: Some(ParseMode::Html),
            caption_entities: None,
            show_caption_above_media: false,
            reply_markup: Some(InlineKeyboardMarkup::default()),
            input_message_content: Some(InputMessageContent::Location(
                InputMessageContentLocation {
                    latitude: 1.0,
                    longitude: 1.0,
                    horizontal_accuracy: None,
                    live_period: None,
                    heading: None,
                    proximity_alert_radius: None,
                },
            )),
        });

        let expected_json = r#"{"type":"video","id":"id","video_file_id":"video_file_id","title":"title","description":"description","caption":"caption","parse_mode":"HTML","reply_markup":{"inline_keyboard":[]},"input_message_content":{"latitude":1.0,"longitude":1.0}}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn video_min() {
        let structure = InlineQueryResult::Video(InlineQueryResultVideo {
            id: String::from("id"),
            video_url: Url::parse("http://video_url/").unwrap(),
            mime_type: Mime::from_str("video/mp4").unwrap(),
            thumbnail_url: Url::parse("http://thumb_url/").unwrap(),
            title: String::from("title"),
            caption: None,
            parse_mode: None,
            caption_entities: None,
            show_caption_above_media: false,
            video_width: None,
            video_height: None,
            video_duration: None,
            description: None,
            reply_markup: None,
            input_message_content: None,
        });

        let expected_json = r#"{"type":"video","id":"id","video_url":"http://video_url/","mime_type":"video/mp4","thumbnail_url":"http://thumb_url/","title":"title"}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn video_full() {
        let structure = InlineQueryResult::Video(InlineQueryResultVideo {
            id: String::from("id"),
            video_url: Url::parse("http://video_url/").unwrap(),
            mime_type: Mime::from_str("video/mp4").unwrap(),
            thumbnail_url: Url::parse("http://thumb_url/").unwrap(),
            title: String::from("title"),
            caption: Some(String::from("caption")),
            parse_mode: Some(ParseMode::Html),
            caption_entities: None,
            show_caption_above_media: false,
            video_width: Some(1),
            video_height: Some(1),
            video_duration: Some(Seconds::from_seconds(1)),
            description: Some(String::from("description")),
            reply_markup: Some(InlineKeyboardMarkup::default()),
            input_message_content: Some(InputMessageContent::Location(
                InputMessageContentLocation {
                    latitude: 1.0,
                    longitude: 1.0,
                    horizontal_accuracy: None,
                    live_period: None,
                    heading: None,
                    proximity_alert_radius: None,
                },
            )),
        });

        let expected_json = r#"{"type":"video","id":"id","video_url":"http://video_url/","mime_type":"video/mp4","thumbnail_url":"http://thumb_url/","title":"title","caption":"caption","parse_mode":"HTML","video_width":1,"video_height":1,"video_duration":1,"description":"description","reply_markup":{"inline_keyboard":[]},"input_message_content":{"latitude":1.0,"longitude":1.0}}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn cached_voice_min() {
        let structure = InlineQueryResult::CachedVoice(InlineQueryResultCachedVoice {
            id: String::from("id"),
            voice_file_id: "voice_file_id".into(),
            title: String::from("title"),
            caption: None,
            parse_mode: None,
            caption_entities: None,
            reply_markup: None,
            input_message_content: None,
        });

        let expected_json =
            r#"{"type":"voice","id":"id","voice_file_id":"voice_file_id","title":"title"}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn cached_voice_full() {
        let structure = InlineQueryResult::CachedVoice(InlineQueryResultCachedVoice {
            id: String::from("id"),
            voice_file_id: "voice_file_id".into(),
            title: String::from("title"),
            caption: Some(String::from("caption")),
            parse_mode: Some(ParseMode::Html),
            caption_entities: None,
            reply_markup: Some(InlineKeyboardMarkup::default()),
            input_message_content: Some(InputMessageContent::Location(
                InputMessageContentLocation {
                    latitude: 1.0,
                    longitude: 1.0,
                    horizontal_accuracy: None,
                    live_period: None,
                    heading: None,
                    proximity_alert_radius: None,
                },
            )),
        });

        let expected_json = r#"{"type":"voice","id":"id","voice_file_id":"voice_file_id","title":"title","caption":"caption","parse_mode":"HTML","reply_markup":{"inline_keyboard":[]},"input_message_content":{"latitude":1.0,"longitude":1.0}}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn voice_min() {
        let structure = InlineQueryResult::Voice(InlineQueryResultVoice {
            id: String::from("id"),
            voice_url: Url::parse("http://voice_url/").unwrap(),
            title: String::from("title"),
            caption: None,
            parse_mode: None,
            caption_entities: None,
            voice_duration: None,
            reply_markup: None,
            input_message_content: None,
        });

        let expected_json =
            r#"{"type":"voice","id":"id","voice_url":"http://voice_url/","title":"title"}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn voice_full() {
        let structure = InlineQueryResult::Voice(InlineQueryResultVoice {
            id: String::from("id"),
            voice_url: Url::parse("http://voice_url/").unwrap(),
            title: String::from("title"),
            caption: Some(String::from("caption")),
            parse_mode: Some(ParseMode::Html),
            caption_entities: None,
            voice_duration: Some(Seconds::from_seconds(1)),
            reply_markup: Some(InlineKeyboardMarkup::default()),
            input_message_content: Some(InputMessageContent::Location(
                InputMessageContentLocation {
                    latitude: 1.0,
                    longitude: 1.0,
                    horizontal_accuracy: None,
                    live_period: None,
                    heading: None,
                    proximity_alert_radius: None,
                },
            )),
        });

        let expected_json = r#"{"type":"voice","id":"id","voice_url":"http://voice_url/","title":"title","caption":"caption","parse_mode":"HTML","voice_duration":1,"reply_markup":{"inline_keyboard":[]},"input_message_content":{"latitude":1.0,"longitude":1.0}}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn article_min() {
        let structure = InlineQueryResult::Article(InlineQueryResultArticle {
            id: String::from("id"),
            title: String::from("title"),
            input_message_content: InputMessageContent::Text(InputMessageContentText {
                message_text: String::from("message_text"),
                entities: None,
                link_preview_options: Some(LinkPreviewOptions {
                    is_disabled: true,
                    url: None,
                    prefer_small_media: false,
                    prefer_large_media: false,
                    show_above_text: false,
                }),
                parse_mode: None,
            }),
            reply_markup: None,
            url: None,
            description: None,
            thumbnail_url: None,
            thumbnail_width: None,
            thumbnail_height: None,
        });

        let expected_json = r#"{"type":"article","id":"id","title":"title","input_message_content":{"message_text":"message_text","link_preview_options":{"is_disabled":true}}}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn article_full() {
        let structure = InlineQueryResult::Article(InlineQueryResultArticle {
            id: String::from("id"),
            title: String::from("title"),
            input_message_content: InputMessageContent::Text(InputMessageContentText {
                message_text: String::from("message_text"),
                entities: None,
                parse_mode: None,
                link_preview_options: Some(LinkPreviewOptions {
                    is_disabled: true,
                    url: None,
                    prefer_small_media: false,
                    prefer_large_media: false,
                    show_above_text: false,
                }),
            }),
            reply_markup: Some(InlineKeyboardMarkup::default()),
            url: Some(Url::parse("http://url/").unwrap()),
            description: Some(String::from("description")),
            thumbnail_url: Some(Url::parse("http://thumb_url/").unwrap()),
            thumbnail_width: Some(1),
            thumbnail_height: Some(1),
        });

        let expected_json = r#"{"type":"article","id":"id","title":"title","input_message_content":{"message_text":"message_text","link_preview_options":{"is_disabled":true}},"reply_markup":{"inline_keyboard":[]},"url":"http://url/","description":"description","thumbnail_url":"http://thumb_url/","thumbnail_width":1,"thumbnail_height":1}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn contact_min() {
        let structure = InlineQueryResult::Contact(InlineQueryResultContact {
            id: String::from("id"),
            phone_number: String::from("phone_number"),
            first_name: String::from("first_name"),
            last_name: None,
            vcard: None,
            reply_markup: None,
            input_message_content: None,
            thumbnail_url: None,
            thumbnail_width: None,
            thumbnail_height: None,
        });

        let expected_json = r#"{"type":"contact","id":"id","phone_number":"phone_number","first_name":"first_name"}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn contact_full() {
        let structure = InlineQueryResult::Contact(InlineQueryResultContact {
            id: String::from("id"),
            phone_number: String::from("phone_number"),
            first_name: String::from("first_name"),
            last_name: Some(String::from("last_name")),
            vcard: Some(String::from("vcard")),
            reply_markup: Some(InlineKeyboardMarkup::default()),
            input_message_content: Some(InputMessageContent::Text(InputMessageContentText {
                message_text: String::from("message_text"),
                entities: None,
                parse_mode: None,
                link_preview_options: Some(LinkPreviewOptions {
                    is_disabled: true,
                    url: None,
                    prefer_small_media: false,
                    prefer_large_media: false,
                    show_above_text: false,
                }),
            })),
            thumbnail_url: Some(Url::parse("http://thumb_url/").unwrap()),
            thumbnail_width: Some(1),
            thumbnail_height: Some(1),
        });

        let expected_json = r#"{"type":"contact","id":"id","phone_number":"phone_number","first_name":"first_name","last_name":"last_name","vcard":"vcard","reply_markup":{"inline_keyboard":[]},"input_message_content":{"message_text":"message_text","link_preview_options":{"is_disabled":true}},"thumbnail_url":"http://thumb_url/","thumbnail_width":1,"thumbnail_height":1}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn game_min() {
        let structure = InlineQueryResult::Game(InlineQueryResultGame {
            id: String::from("id"),
            game_short_name: String::from("game_short_name"),
            reply_markup: None,
        });

        let expected_json = r#"{"type":"game","id":"id","game_short_name":"game_short_name"}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn game_full() {
        let structure = InlineQueryResult::Game(InlineQueryResultGame {
            id: String::from("id"),
            game_short_name: String::from("game_short_name"),
            reply_markup: Some(InlineKeyboardMarkup::default()),
        });

        let expected_json = r#"{"type":"game","id":"id","game_short_name":"game_short_name","reply_markup":{"inline_keyboard":[]}}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn location_min() {
        let structure = InlineQueryResult::Location(InlineQueryResultLocation {
            id: String::from("id"),
            latitude: 1.0,
            longitude: 1.0,
            title: String::from("title"),
            horizontal_accuracy: None,
            live_period: None,
            heading: None,
            proximity_alert_radius: None,
            reply_markup: None,
            input_message_content: None,
            thumbnail_url: None,
            thumbnail_width: None,
            thumbnail_height: None,
        });

        let expected_json =
            r#"{"type":"location","id":"id","latitude":1.0,"longitude":1.0,"title":"title"}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn location_full() {
        let structure = InlineQueryResult::Location(InlineQueryResultLocation {
            id: String::from("id"),
            latitude: 1.0,
            longitude: 1.0,
            title: String::from("title"),
            horizontal_accuracy: Some(1.0),
            live_period: Some(1.into()),
            heading: Some(1),
            proximity_alert_radius: Some(1),
            reply_markup: Some(InlineKeyboardMarkup::default()),
            input_message_content: Some(InputMessageContent::Text(InputMessageContentText {
                message_text: String::from("message_text"),
                entities: None,
                parse_mode: None,
                link_preview_options: Some(LinkPreviewOptions {
                    is_disabled: true,
                    url: None,
                    prefer_small_media: false,
                    prefer_large_media: false,
                    show_above_text: false,
                }),
            })),
            thumbnail_url: Some(Url::parse("http://thumb_url/").unwrap()),
            thumbnail_width: Some(1),
            thumbnail_height: Some(1),
        });

        let expected_json = r#"{"type":"location","id":"id","latitude":1.0,"longitude":1.0,"title":"title","horizontal_accuracy":1.0,"live_period":1,"heading":1,"proximity_alert_radius":1,"reply_markup":{"inline_keyboard":[]},"input_message_content":{"message_text":"message_text","link_preview_options":{"is_disabled":true}},"thumbnail_url":"http://thumb_url/","thumbnail_width":1,"thumbnail_height":1}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    #[test]
    fn venue_min() {
        let structure = InlineQueryResult::Venue(InlineQueryResultVenue {
            id: String::from("id"),
            latitude: 1.0,
            longitude: 1.0,
            title: String::from("title"),
            address: String::from("address"),
            foursquare_id: None,
            foursquare_type: None,
            google_place_id: None,
            google_place_type: None,
            reply_markup: None,
            input_message_content: None,
            thumbnail_url: None,
            thumbnail_width: None,
            thumbnail_height: None,
        });

        let expected_json = r#"{"type":"venue","id":"id","latitude":1.0,"longitude":1.0,"title":"title","address":"address"}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }

    /// Minimal wire shapes for every `InlineQueryResult` variant.
    const MINIMAL_WIRES: [&str; 20] = [
        r#"{"type":"audio","id":"id","audio_file_id":"audio_file_id"}"#,
        r#"{"type":"audio","id":"id","audio_url":"http://audio_url/","title":"title"}"#,
        r#"{"type":"document","id":"id","title":"title","document_file_id":"document_file_id"}"#,
        r#"{"type":"document","id":"id","title":"title","document_url":"http://document_url/","mime_type":"application/pdf"}"#,
        r#"{"type":"gif","id":"id","gif_file_id":"gif_file_id"}"#,
        r#"{"type":"gif","id":"id","gif_url":"http://gif_url/","thumbnail_url":"http://thumb_url/"}"#,
        r#"{"type":"mpeg4_gif","id":"id","mpeg4_file_id":"mpeg4_file_id"}"#,
        r#"{"type":"mpeg4_gif","id":"id","mpeg4_url":"http://mpeg4_url/","thumbnail_url":"http://thumb_url/"}"#,
        r#"{"type":"photo","id":"id","photo_file_id":"photo_file_id"}"#,
        r#"{"type":"photo","id":"id","photo_url":"http://photo_url/","thumbnail_url":"http://thumb_url/"}"#,
        r#"{"type":"sticker","id":"id","sticker_file_id":"sticker_file_id"}"#,
        r#"{"type":"video","id":"id","video_file_id":"video_file_id","title":"title"}"#,
        r#"{"type":"video","id":"id","video_url":"http://video_url/","mime_type":"video/mp4","thumbnail_url":"http://thumb_url/","title":"title"}"#,
        r#"{"type":"voice","id":"id","voice_file_id":"voice_file_id","title":"title"}"#,
        r#"{"type":"voice","id":"id","voice_url":"http://voice_url/","title":"title"}"#,
        r#"{"type":"article","id":"id","title":"title","input_message_content":{"message_text":"message_text"}}"#,
        r#"{"type":"contact","id":"id","phone_number":"phone_number","first_name":"first_name"}"#,
        r#"{"type":"game","id":"id","game_short_name":"game_short_name"}"#,
        r#"{"type":"location","id":"id","latitude":1.0,"longitude":1.0,"title":"title"}"#,
        r#"{"type":"venue","id":"id","latitude":1.0,"longitude":1.0,"title":"title","address":"address"}"#,
    ];

    /// Serializes `wire` with `keys` moved to the end, in the supplied order.
    /// This forces the discriminator fallbacks instead of the streaming path.
    fn move_keys_to_end(wire: &str, keys: &[&str]) -> String {
        let value: serde_json::Value = serde_json::from_str(wire).unwrap();
        let mut object = value.as_object().unwrap().clone();
        let mut tail = Vec::new();
        for key in keys {
            tail.push((*key, object.remove(*key).unwrap()));
        }

        let mut fields = Vec::new();
        for (key, value) in object {
            fields.push(format!(
                "{}:{}",
                serde_json::to_string(&key).unwrap(),
                serde_json::to_string(&value).unwrap()
            ));
        }
        for (key, value) in tail {
            fields.push(format!(
                "{}:{}",
                serde_json::to_string(key).unwrap(),
                serde_json::to_string(&value).unwrap()
            ));
        }
        format!("{{{}}}", fields.join(","))
    }

    #[test]
    fn every_variant_decodes_with_type_last_and_from_value() {
        for wire in MINIMAL_WIRES {
            let direct: InlineQueryResult = serde_json::from_str(wire).unwrap();

            let late = move_keys_to_end(wire, &["type"]);
            let late_decoded: InlineQueryResult = serde_json::from_str(&late).unwrap();
            assert_eq!(late_decoded, direct, "{late}");

            let value: serde_json::Value = serde_json::from_str(wire).unwrap();
            let from_value: InlineQueryResult = serde_json::from_value(value).unwrap();
            assert_eq!(from_value, direct, "{wire}");
        }
    }

    #[test]
    fn kind_after_container_keeps_nested_numbers() {
        let wire = r#"{"type":"video","id":"id","video_url":"http://video_url/","mime_type":"video/mp4","thumbnail_url":"http://thumb_url/","title":"title","caption":"caption","parse_mode":"HTML","video_width":1,"video_height":1,"video_duration":1,"description":"description","reply_markup":{"inline_keyboard":[]},"input_message_content":{"latitude":1.5,"longitude":2.5}}"#;
        let direct: InlineQueryResult = serde_json::from_str(wire).unwrap();

        // The payload container precedes the cached/non-cached discriminator;
        // `type` is last, so both fallback dispatchers are exercised.
        let late = move_keys_to_end(wire, &["video_url", "type"]);
        let late_decoded: InlineQueryResult = serde_json::from_str(&late).unwrap();
        assert_eq!(late_decoded, direct, "{late}");

        let value: serde_json::Value = serde_json::from_str(&late).unwrap();
        let from_value: InlineQueryResult = serde_json::from_value(value).unwrap();
        assert_eq!(from_value, direct);
    }

    #[test]
    fn valid_rich_map_decodes_through_from_value() {
        let wire = r#"{"type":"article","id":"rich","title":"Rich","input_message_content":{"rich_message":{"blocks":[{"type":"map","location":{"latitude":12.5,"longitude":3.125},"zoom":10,"width":200,"height":120}]}}}"#;
        let value: serde_json::Value = serde_json::from_str(wire).unwrap();
        let result: InlineQueryResult = serde_json::from_value(value).unwrap();
        assert!(matches!(result, InlineQueryResult::Article(_)));
    }

    #[test]
    fn marker_shaped_numeric_fields_are_rejected_in_all_dispatch_orders() {
        for wire in [
            r#"{"type":"location","id":"id","latitude":{"$serde_json::private::Number":"1"},"longitude":1.0,"title":"title"}"#,
            r#"{"type":"location","id":"id","latitude":{},"longitude":1.0,"title":"title"}"#,
            r#"{"id":"id","latitude":{"$serde_json::private::Number":"1"},"longitude":1.0,"title":"title","type":"location"}"#,
            r#"{"type":"video","id":"id","input_message_content":{"latitude":{"$serde_json::private::Number":"1"},"longitude":1.0},"video_url":"http://video_url/","mime_type":"video/mp4","thumbnail_url":"http://thumb_url/","title":"title"}"#,
            r#"{"type":"article","id":"rich","title":"Rich","input_message_content":{"rich_message":{"blocks":[{"type":"map","location":{"latitude":{"$serde_json::private::Number":"12.5"},"longitude":3.125},"zoom":10,"width":200,"height":120}]}}}"#,
        ] {
            assert!(serde_json::from_str::<InlineQueryResult>(wire).is_err(), "{wire}");
        }
    }

    #[test]
    fn conflicting_kind_fields_are_rejected_independent_of_order() {
        for wire in [
            r#"{"type":"audio","id":"id","audio_file_id":"x","audio_url":"http://audio_url/","title":"title"}"#,
            r#"{"type":"audio","id":"id","audio_url":"http://audio_url/","title":"title","audio_file_id":"x"}"#,
            r#"{"type":"audio","id":"id","input_message_content":{"message_text":"x"},"audio_file_id":"x","audio_url":"http://audio_url/","title":"title"}"#,
            r#"{"type":"audio","id":"id","input_message_content":{"message_text":"x"},"audio_url":"http://audio_url/","title":"title","audio_file_id":"x"}"#,
        ] {
            let error = serde_json::from_str::<InlineQueryResult>(wire).unwrap_err();
            assert!(error.to_string().contains("conflicting discriminator field"), "{error}");
        }
    }

    #[test]
    fn duplicate_keys_are_rejected_in_fast_and_late_paths() {
        for wire in [
            r#"{"type":"audio","id":"a","id":"b","audio_file_id":"x"}"#,
            r#"{"type":"audio","id":"a","audio_file_id":"x","audio_file_id":"y"}"#,
            r#"{"id":"a","audio_file_id":"x","type":"audio","id":"b"}"#,
            r#"{"type":"audio","id":"a","input_message_content":{"message_text":"x"},"audio_file_id":"x","id":"b"}"#,
        ] {
            assert!(serde_json::from_str::<InlineQueryResult>(wire).is_err(), "{wire}");
        }
    }

    #[test]
    fn optional_numeric_fields_accept_explicit_null() {
        // Direct `InputMessageContent` location: omitted and explicit `null`
        // for the optional numeric fields decode identically, and present
        // values are preserved.
        let omitted: InputMessageContent =
            serde_json::from_str(r#"{"latitude":55.75,"longitude":37.6173}"#).unwrap();
        let nulls: InputMessageContent = serde_json::from_str(
            r#"{"latitude":55.75,"longitude":37.6173,"horizontal_accuracy":null,"heading":null,"live_period":null,"proximity_alert_radius":null}"#,
        )
        .unwrap();
        assert_eq!(omitted, nulls);

        let values: InputMessageContent = serde_json::from_str(
            r#"{"latitude":55.75,"longitude":37.6173,"horizontal_accuracy":10.5,"heading":90,"live_period":900,"proximity_alert_radius":1000}"#,
        )
        .unwrap();
        let InputMessageContent::Location(location) = values else {
            panic!("expected a location shape");
        };
        assert_eq!(location.horizontal_accuracy, Some(10.5));
        assert_eq!(location.heading, Some(90));
        assert_eq!(location.live_period, Some(crate::types::LivePeriod::from_u32(900)));
        assert_eq!(location.proximity_alert_radius, Some(1000));

        // Direct invoice: the optional tip/photo fields follow the same rule.
        let invoice_base = r#"{"title":"t","description":"d","payload":"p","currency":"USD","prices":[{"label":"l","amount":1}]"#;
        let omitted: InputMessageContent =
            serde_json::from_str(&format!("{invoice_base}}}")).unwrap();
        let nulls: InputMessageContent = serde_json::from_str(&format!(
            "{invoice_base},\"max_tip_amount\":null,\"photo_size\":null,\"photo_width\":null,\"\
             photo_height\":null}}"
        ))
        .unwrap();
        assert_eq!(omitted, nulls);

        let values: InputMessageContent = serde_json::from_str(&format!(
            "{invoice_base},\"max_tip_amount\":145,\"photo_size\":2048,\"photo_width\":640,\"\
             photo_height\":480}}"
        ))
        .unwrap();
        let InputMessageContent::Invoice(invoice) = values else {
            panic!("expected an invoice shape");
        };
        assert_eq!(invoice.max_tip_amount, Some(145));
        assert_eq!(invoice.photo_size, Some(2048));
        assert_eq!(invoice.photo_width, Some(640));
        assert_eq!(invoice.photo_height, Some(480));

        // The same values through `InlineQueryResult`, with `type` first and
        // last (the late-tag fallback rebuilds `input_message_content`).
        for wire in [
            r#"{"type":"article","id":"id","title":"t","input_message_content":{"latitude":55.75,"longitude":37.6173,"horizontal_accuracy":null,"heading":null}}"#,
            r#"{"type":"article","id":"id","title":"t","input_message_content":{"title":"t","description":"d","payload":"p","currency":"USD","prices":[{"label":"l","amount":1}],"max_tip_amount":null,"photo_size":null}}"#,
        ] {
            let direct: InlineQueryResult = serde_json::from_str(wire).unwrap();
            let late = move_keys_to_end(wire, &["type"]);
            let late_decoded: InlineQueryResult = serde_json::from_str(&late).unwrap();
            assert_eq!(late_decoded, direct, "{late}");
        }

        // Object-shaped values for the optional numeric fields are still
        // rejected, in both dispatch orders.
        for wire in [
            r#"{"latitude":55.75,"longitude":37.6173,"horizontal_accuracy":{"$serde_json::private::Number":"1"}}"#,
            r#"{"type":"article","id":"id","title":"t","input_message_content":{"latitude":55.75,"longitude":37.6173,"horizontal_accuracy":{"$serde_json::private::Number":"1"}}}"#,
        ] {
            if wire.starts_with("{\"type\"") {
                assert!(serde_json::from_str::<InlineQueryResult>(wire).is_err(), "{wire}");
            } else {
                assert!(serde_json::from_str::<InputMessageContent>(wire).is_err(), "{wire}");
            }
        }
    }

    #[test]
    fn foreign_variant_fields_are_ignored_in_both_orders() {
        // A field that does not belong to the selected variant must stay
        // ignored (as the released decoder had it), even when its value does
        // not match the type the same name has in another variant.
        for wire in [
            r#"{"type":"game","id":"id","game_short_name":"g","latitude":"not-a-number"}"#,
            r#"{"type":"game","id":"id","game_short_name":"g","latitude":{"$serde_json::private::Number":"1"}}"#,
            r#"{"type":"article","id":"id","title":"t","input_message_content":{"message_text":"x"},"video_width":"wide"}"#,
        ] {
            let direct: InlineQueryResult = serde_json::from_str(wire).unwrap();
            let late = move_keys_to_end(wire, &["type"]);
            let late_decoded: InlineQueryResult = serde_json::from_str(&late).unwrap();
            assert_eq!(late_decoded, direct, "{late}");
        }
    }

    #[test]
    fn entry_points_agree_on_nested_and_ap_numbers() {
        // The same wire through `from_str`, `from_slice`, `from_reader` and
        // `from_value` decodes identically, including genuine numbers with
        // `type` last (under `arbitrary_precision` these arrive at generic
        // capture as marker maps).
        let wire = r#"{"id":"id","input_message_content":{"latitude":1.5,"longitude":2.5},"video_url":"http://video_url/","mime_type":"video/mp4","thumbnail_url":"http://thumb_url/","title":"title","video_width":1280,"type":"video"}"#;
        let expected: InlineQueryResult = serde_json::from_str(wire).unwrap();
        assert_eq!(serde_json::from_slice::<InlineQueryResult>(wire.as_bytes()).unwrap(), expected);
        assert_eq!(
            serde_json::from_reader::<_, InlineQueryResult>(wire.as_bytes()).unwrap(),
            expected
        );
        let value: serde_json::Value = serde_json::from_str(wire).unwrap();
        assert_eq!(serde_json::from_value::<InlineQueryResult>(value).unwrap(), expected);

        // Boundary (documented in `wire_decode`): a literal marker object is
        // reconstructed as a number only where the format presents genuine
        // numbers that way. With `type` first the streaming typed read
        // rejects it through every entry point.
        let marker_first = r#"{"type":"location","id":"id","latitude":{"$serde_json::private::Number":"1"},"longitude":1.0,"title":"title"}"#;
        assert!(serde_json::from_str::<InlineQueryResult>(marker_first).is_err());
        assert!(serde_json::from_slice::<InlineQueryResult>(marker_first.as_bytes()).is_err());
        assert!(serde_json::from_reader::<_, InlineQueryResult>(marker_first.as_bytes()).is_err());
    }

    #[test]
    fn ron_struct_form_decodes_into_input_message_content() {
        // RON's ordinary struct form (what `ron::to_string` emits for an
        // untagged payload), not just the quoted map form.
        let text: InputMessageContent = ron::from_str(r#"(message_text:"x")"#).unwrap();
        assert!(matches!(text, InputMessageContent::Text(_)));

        let location: InputMessageContent =
            ron::from_str(r#"(latitude:55.75,longitude:37.6173)"#).unwrap();
        let InputMessageContent::Location(location) = location else {
            panic!("expected a location shape");
        };
        assert_eq!(location.latitude.to_bits(), 55.75_f64.to_bits());

        let encoded = ron::to_string(&text).unwrap();
        let decoded: InputMessageContent = ron::from_str(&encoded).unwrap();
        assert_eq!(decoded, text);
    }

    #[test]
    fn negative_zero_latitude_keeps_its_sign_in_both_orders() {
        for lexeme in ["-0", "-0.0", "-0e0"] {
            let first_wire = format!(
                r#"{{"type":"location","id":"id","latitude":{lexeme},"longitude":1.0,"title":"title"}}"#
            );
            let last_wire = format!(
                r#"{{"id":"id","latitude":{lexeme},"longitude":1.0,"title":"title","type":"location"}}"#
            );
            let InlineQueryResult::Location(first) = serde_json::from_str(&first_wire).unwrap()
            else {
                panic!("expected location")
            };
            let InlineQueryResult::Location(last) = serde_json::from_str(&last_wire).unwrap()
            else {
                panic!("expected location")
            };
            assert_eq!(first.latitude.to_bits(), (-0.0_f64).to_bits(), "{lexeme} first");
            assert_eq!(last.latitude.to_bits(), first.latitude.to_bits(), "{lexeme} last");
        }
        for lexeme in ["0", "0.0"] {
            let last_wire = format!(
                r#"{{"id":"id","latitude":{lexeme},"longitude":1.0,"title":"title","type":"location"}}"#
            );
            let InlineQueryResult::Location(last) = serde_json::from_str(&last_wire).unwrap()
            else {
                panic!("expected location")
            };
            assert_eq!(last.latitude.to_bits(), 0.0_f64.to_bits(), "{lexeme} last");
        }
    }

    #[test]
    fn overflowing_latitude_is_rejected_in_both_orders() {
        for wire in [
            r#"{"type":"location","id":"id","latitude":1e400,"longitude":1.0,"title":"title"}"#,
            r#"{"id":"id","latitude":1e400,"longitude":1.0,"title":"title","type":"location"}"#,
        ] {
            assert!(serde_json::from_str::<InlineQueryResult>(wire).is_err(), "{wire}");
        }
    }

    #[test]
    fn ron_decodes_with_type_and_kind_in_any_order() {
        // Differential parity with the released decoder: RON (a
        // human-readable non-JSON format) keeps working with `type` and the
        // cached/non-cached discriminator in any field order.
        let first: InlineQueryResult = ron::from_str(
            r#"{"type": "location", "id": "id", "latitude": 55.75, "longitude": 37.6173, "title": "t"}"#,
        )
        .unwrap();
        let last: InlineQueryResult = ron::from_str(
            r#"{"id": "id", "latitude": 55.75, "longitude": 37.6173, "title": "t", "type": "location"}"#,
        )
        .unwrap();
        assert_eq!(first, last);

        let video: InlineQueryResult = ron::from_str(
            r#"{"id": "id", "input_message_content": {"latitude": 1.5, "longitude": 2.5}, "video_url": "http://video_url/", "mime_type": "video/mp4", "thumbnail_url": "http://thumb_url/", "title": "title", "type": "video"}"#,
        )
        .unwrap();
        assert!(matches!(video, InlineQueryResult::Video(_)));
    }
}
