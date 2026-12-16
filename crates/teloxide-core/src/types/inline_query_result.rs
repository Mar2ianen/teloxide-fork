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
            Self::CachedAudio(value) => value.input_message_content.as_deref(),
            Self::CachedDocument(value) => value.input_message_content.as_deref(),
            Self::CachedGif(value) => value.input_message_content.as_deref(),
            Self::CachedMpeg4Gif(value) => value.input_message_content.as_deref(),
            Self::CachedPhoto(value) => value.input_message_content.as_deref(),
            Self::CachedSticker(value) => value.input_message_content.as_deref(),
            Self::CachedVideo(value) => value.input_message_content.as_deref(),
            Self::CachedVoice(value) => value.input_message_content.as_deref(),
            Self::Article(value) => Some(&value.input_message_content),
            Self::Audio(value) => value.input_message_content.as_deref(),
            Self::Contact(value) => value.input_message_content.as_deref(),
            Self::Game(_) => None,
            Self::Document(value) => value.input_message_content.as_deref(),
            Self::Gif(value) => value.input_message_content.as_deref(),
            Self::Location(value) => value.input_message_content.as_deref(),
            Self::Mpeg4Gif(value) => value.input_message_content.as_deref(),
            Self::Photo(value) => value.input_message_content.as_deref(),
            Self::Venue(value) => value.input_message_content.as_deref(),
            Self::Video(value) => value.input_message_content.as_deref(),
            Self::Voice(value) => value.input_message_content.as_deref(),
        }
    }
}

impl InputFileLike for InlineQueryResult {
    fn copy_into(&self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        match self {
            Self::CachedAudio(v) => v.input_message_content.copy_into(only_attachments, into),
            Self::CachedDocument(v) => v.input_message_content.copy_into(only_attachments, into),
            Self::CachedGif(v) => v.input_message_content.copy_into(only_attachments, into),
            Self::CachedMpeg4Gif(v) => v.input_message_content.copy_into(only_attachments, into),
            Self::CachedPhoto(v) => v.input_message_content.copy_into(only_attachments, into),
            Self::CachedSticker(v) => v.input_message_content.copy_into(only_attachments, into),
            Self::CachedVideo(v) => v.input_message_content.copy_into(only_attachments, into),
            Self::CachedVoice(v) => v.input_message_content.copy_into(only_attachments, into),
            Self::Article(v) => v.input_message_content.copy_into(only_attachments, into),
            Self::Audio(v) => v.input_message_content.copy_into(only_attachments, into),
            Self::Contact(v) => v.input_message_content.copy_into(only_attachments, into),
            Self::Document(v) => v.input_message_content.copy_into(only_attachments, into),
            Self::Gif(v) => v.input_message_content.copy_into(only_attachments, into),
            Self::Location(v) => v.input_message_content.copy_into(only_attachments, into),
            Self::Mpeg4Gif(v) => v.input_message_content.copy_into(only_attachments, into),
            Self::Photo(v) => v.input_message_content.copy_into(only_attachments, into),
            Self::Venue(v) => v.input_message_content.copy_into(only_attachments, into),
            Self::Video(v) => v.input_message_content.copy_into(only_attachments, into),
            Self::Voice(v) => v.input_message_content.copy_into(only_attachments, into),
            Self::Game(_) => {}
        }
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        match self {
            Self::CachedAudio(v) => v.input_message_content.move_into(only_attachments, into),
            Self::CachedDocument(v) => v.input_message_content.move_into(only_attachments, into),
            Self::CachedGif(v) => v.input_message_content.move_into(only_attachments, into),
            Self::CachedMpeg4Gif(v) => v.input_message_content.move_into(only_attachments, into),
            Self::CachedPhoto(v) => v.input_message_content.move_into(only_attachments, into),
            Self::CachedSticker(v) => v.input_message_content.move_into(only_attachments, into),
            Self::CachedVideo(v) => v.input_message_content.move_into(only_attachments, into),
            Self::CachedVoice(v) => v.input_message_content.move_into(only_attachments, into),
            Self::Article(v) => v.input_message_content.move_into(only_attachments, into),
            Self::Audio(v) => v.input_message_content.move_into(only_attachments, into),
            Self::Contact(v) => v.input_message_content.move_into(only_attachments, into),
            Self::Document(v) => v.input_message_content.move_into(only_attachments, into),
            Self::Gif(v) => v.input_message_content.move_into(only_attachments, into),
            Self::Location(v) => v.input_message_content.move_into(only_attachments, into),
            Self::Mpeg4Gif(v) => v.input_message_content.move_into(only_attachments, into),
            Self::Photo(v) => v.input_message_content.move_into(only_attachments, into),
            Self::Venue(v) => v.input_message_content.move_into(only_attachments, into),
            Self::Video(v) => v.input_message_content.move_into(only_attachments, into),
            Self::Voice(v) => v.input_message_content.move_into(only_attachments, into),
            Self::Game(_) => {}
        }
    }
}

mod raw {
    use super::*;

    #[derive(Serialize, Deserialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    #[serde(untagged)]
    pub(super) enum AudioKind {
        Cached(Box<InlineQueryResultCachedAudio>),
        NonCached(Box<InlineQueryResultAudio>),
    }

    #[derive(Serialize, Deserialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    #[serde(untagged)]
    pub(super) enum DocumentKind {
        Cached(Box<InlineQueryResultCachedDocument>),
        NonCached(Box<InlineQueryResultDocument>),
    }

    #[derive(Serialize, Deserialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    #[serde(untagged)]
    pub(super) enum GifKind {
        Cached(Box<InlineQueryResultCachedGif>),
        NonCached(Box<InlineQueryResultGif>),
    }

    #[derive(Serialize, Deserialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    #[serde(untagged)]
    pub(super) enum Mpeg4GifKind {
        Cached(Box<InlineQueryResultCachedMpeg4Gif>),
        NonCached(Box<InlineQueryResultMpeg4Gif>),
    }

    #[derive(Serialize, Deserialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    #[serde(untagged)]
    pub(super) enum PhotoKind {
        Cached(Box<InlineQueryResultCachedPhoto>),
        NonCached(Box<InlineQueryResultPhoto>),
    }

    #[derive(Serialize, Deserialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    #[serde(untagged)]
    pub(super) enum VideoKind {
        Cached(Box<InlineQueryResultCachedVideo>),
        NonCached(Box<InlineQueryResultVideo>),
    }

    #[derive(Serialize, Deserialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    #[serde(untagged)]
    pub(super) enum VoiceKind {
        Cached(Box<InlineQueryResultCachedVoice>),
        NonCached(Box<InlineQueryResultVoice>),
    }

    #[derive(Serialize, Deserialize)]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    #[serde(tag = "type")]
    #[serde(rename_all = "snake_case")]
    pub(super) enum InlineQueryResult {
        // Types which have a cached and non-cached variant must be listed here
        Audio(AudioKind),
        Document(DocumentKind),
        Gif(GifKind),
        #[serde(rename = "mpeg4_gif")]
        Mpeg4Gif(Mpeg4GifKind),
        Photo(PhotoKind),
        Video(VideoKind),
        Voice(VoiceKind),

        // Types which have only a cached variant must be listed here
        #[serde(rename = "sticker")]
        CachedSticker(InlineQueryResultCachedSticker),

        // Types which have only a non-cached variant must be listed here
        Article(InlineQueryResultArticle),
        Contact(InlineQueryResultContact),
        Game(InlineQueryResultGame),
        Location(InlineQueryResultLocation),
        Venue(InlineQueryResultVenue),
    }

    impl From<InlineQueryResult> for super::InlineQueryResult {
        fn from(raw: InlineQueryResult) -> Self {
            match raw {
                InlineQueryResult::Audio(AudioKind::Cached(audio)) => {
                    super::InlineQueryResult::CachedAudio(*audio)
                }
                InlineQueryResult::Audio(AudioKind::NonCached(audio)) => {
                    super::InlineQueryResult::Audio(*audio)
                }
                InlineQueryResult::Document(DocumentKind::Cached(document)) => {
                    super::InlineQueryResult::CachedDocument(*document)
                }
                InlineQueryResult::Document(DocumentKind::NonCached(document)) => {
                    super::InlineQueryResult::Document(*document)
                }
                InlineQueryResult::Gif(GifKind::Cached(gif)) => {
                    super::InlineQueryResult::CachedGif(*gif)
                }
                InlineQueryResult::Gif(GifKind::NonCached(gif)) => {
                    super::InlineQueryResult::Gif(*gif)
                }
                InlineQueryResult::Mpeg4Gif(Mpeg4GifKind::Cached(gif)) => {
                    super::InlineQueryResult::CachedMpeg4Gif(*gif)
                }
                InlineQueryResult::Mpeg4Gif(Mpeg4GifKind::NonCached(gif)) => {
                    super::InlineQueryResult::Mpeg4Gif(*gif)
                }
                InlineQueryResult::Photo(PhotoKind::Cached(photo)) => {
                    super::InlineQueryResult::CachedPhoto(*photo)
                }
                InlineQueryResult::Photo(PhotoKind::NonCached(photo)) => {
                    super::InlineQueryResult::Photo(*photo)
                }
                InlineQueryResult::Video(VideoKind::Cached(video)) => {
                    super::InlineQueryResult::CachedVideo(*video)
                }
                InlineQueryResult::Video(VideoKind::NonCached(video)) => {
                    super::InlineQueryResult::Video(*video)
                }
                InlineQueryResult::Voice(VoiceKind::Cached(voice)) => {
                    super::InlineQueryResult::CachedVoice(*voice)
                }
                InlineQueryResult::Voice(VoiceKind::NonCached(voice)) => {
                    super::InlineQueryResult::Voice(*voice)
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
                    InlineQueryResult::Audio(AudioKind::Cached(Box::new(audio)))
                }
                super::InlineQueryResult::Audio(audio) => {
                    InlineQueryResult::Audio(AudioKind::NonCached(Box::new(audio)))
                }
                super::InlineQueryResult::CachedDocument(document) => {
                    InlineQueryResult::Document(DocumentKind::Cached(Box::new(document)))
                }
                super::InlineQueryResult::Document(document) => {
                    InlineQueryResult::Document(DocumentKind::NonCached(Box::new(document)))
                }
                super::InlineQueryResult::CachedGif(gif) => {
                    InlineQueryResult::Gif(GifKind::Cached(Box::new(gif)))
                }
                super::InlineQueryResult::Gif(gif) => {
                    InlineQueryResult::Gif(GifKind::NonCached(Box::new(gif)))
                }
                super::InlineQueryResult::CachedMpeg4Gif(gif) => {
                    InlineQueryResult::Mpeg4Gif(Mpeg4GifKind::Cached(Box::new(gif)))
                }
                super::InlineQueryResult::Mpeg4Gif(gif) => {
                    InlineQueryResult::Mpeg4Gif(Mpeg4GifKind::NonCached(Box::new(gif)))
                }
                super::InlineQueryResult::CachedPhoto(photo) => {
                    InlineQueryResult::Photo(PhotoKind::Cached(Box::new(photo)))
                }
                super::InlineQueryResult::Photo(photo) => {
                    InlineQueryResult::Photo(PhotoKind::NonCached(Box::new(photo)))
                }
                super::InlineQueryResult::CachedVideo(video) => {
                    InlineQueryResult::Video(VideoKind::Cached(Box::new(video)))
                }
                super::InlineQueryResult::Video(video) => {
                    InlineQueryResult::Video(VideoKind::NonCached(Box::new(video)))
                }
                super::InlineQueryResult::CachedVoice(voice) => {
                    InlineQueryResult::Voice(VoiceKind::Cached(Box::new(voice)))
                }
                super::InlineQueryResult::Voice(voice) => {
                    InlineQueryResult::Voice(VoiceKind::NonCached(Box::new(voice)))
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
    fn rich_input_message_content_is_not_deserialized() {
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
            input_message_content: Some(Box::new(InputMessageContent::Text(
                InputMessageContentText {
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
                },
            ))),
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
            input_message_content: Some(Box::new(InputMessageContent::Text(
                InputMessageContentText {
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
                },
            ))),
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
            input_message_content: Some(Box::new(InputMessageContent::Text(
                InputMessageContentText {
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
                },
            ))),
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
            input_message_content: Some(Box::new(InputMessageContent::Text(
                InputMessageContentText {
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
                },
            ))),
            thumbnail_url: Some(Box::new(reqwest::Url::parse("http://thumb_url/").unwrap())),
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
            input_message_content: Some(Box::new(InputMessageContent::Text(
                InputMessageContentText {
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
                },
            ))),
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
            input_message_content: Some(Box::new(InputMessageContent::Text(
                InputMessageContentText {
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
                },
            ))),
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
            input_message_content: Some(Box::new(InputMessageContent::Text(
                InputMessageContentText {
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
                },
            ))),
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
            input_message_content: Some(Box::new(InputMessageContent::Text(
                InputMessageContentText {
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
                },
            ))),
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
            input_message_content: Some(Box::new(InputMessageContent::Text(
                InputMessageContentText {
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
                },
            ))),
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
            input_message_content: Some(Box::new(InputMessageContent::Text(
                InputMessageContentText {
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
                },
            ))),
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
            input_message_content: Some(Box::new(InputMessageContent::Text(
                InputMessageContentText {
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
                },
            ))),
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
            input_message_content: Some(Box::new(InputMessageContent::Location(
                InputMessageContentLocation {
                    latitude: 1.0,
                    longitude: 1.0,
                    horizontal_accuracy: None,
                    live_period: None,
                    heading: None,
                    proximity_alert_radius: None,
                },
            ))),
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
            input_message_content: Some(Box::new(InputMessageContent::Location(
                InputMessageContentLocation {
                    latitude: 1.0,
                    longitude: 1.0,
                    horizontal_accuracy: None,
                    live_period: None,
                    heading: None,
                    proximity_alert_radius: None,
                },
            ))),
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
            input_message_content: Some(Box::new(InputMessageContent::Location(
                InputMessageContentLocation {
                    latitude: 1.0,
                    longitude: 1.0,
                    horizontal_accuracy: None,
                    live_period: None,
                    heading: None,
                    proximity_alert_radius: None,
                },
            ))),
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
            input_message_content: Some(Box::new(InputMessageContent::Location(
                InputMessageContentLocation {
                    latitude: 1.0,
                    longitude: 1.0,
                    horizontal_accuracy: None,
                    live_period: None,
                    heading: None,
                    proximity_alert_radius: None,
                },
            ))),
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
            url: Some(Box::new(Url::parse("http://url/").unwrap())),
            description: Some(String::from("description")),
            thumbnail_url: Some(Box::new(Url::parse("http://thumb_url/").unwrap())),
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
            input_message_content: Some(Box::new(InputMessageContent::Text(
                InputMessageContentText {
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
                },
            ))),
            thumbnail_url: Some(Box::new(Url::parse("http://thumb_url/").unwrap())),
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
            input_message_content: Some(Box::new(InputMessageContent::Text(
                InputMessageContentText {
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
                },
            ))),
            thumbnail_url: Some(Box::new(Url::parse("http://thumb_url/").unwrap())),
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

    #[test]
    fn venue_full() {
        let structure = InlineQueryResult::Venue(InlineQueryResultVenue {
            id: String::from("id"),
            latitude: 1.0,
            longitude: 1.0,
            title: String::from("title"),
            address: String::from("address"),
            foursquare_id: Some(String::from("foursquare_id")),
            foursquare_type: Some(String::from("foursquare_type")),
            google_place_id: Some(String::from("google_place_id")),
            google_place_type: Some(String::from("google_place_type")),
            reply_markup: Some(InlineKeyboardMarkup::default()),
            input_message_content: Some(Box::new(InputMessageContent::Text(
                InputMessageContentText {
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
                },
            ))),
            thumbnail_url: Some(Box::new(Url::parse("http://thumb_url/").unwrap())),
            thumbnail_width: Some(1),
            thumbnail_height: Some(1),
        });

        let expected_json = r#"{"type":"venue","id":"id","latitude":1.0,"longitude":1.0,"title":"title","address":"address","foursquare_id":"foursquare_id","foursquare_type":"foursquare_type","google_place_id":"google_place_id","google_place_type":"google_place_type","reply_markup":{"inline_keyboard":[]},"input_message_content":{"message_text":"message_text","link_preview_options":{"is_disabled":true}},"thumbnail_url":"http://thumb_url/","thumbnail_width":1,"thumbnail_height":1}"#;
        let actual_json = serde_json::to_string(&structure).unwrap();

        assert_eq!(expected_json, actual_json);
        let decoded: InlineQueryResult = serde_json::from_str(&actual_json).unwrap();
        assert_eq!(structure, decoded);
    }
    #[test]
    fn inline_result_setters_without_generic_params_chain() {
        // `thumbnail_url` and `horizontal_accuracy` used to declare an
        // unconstrained `<S>` that ordinary calls could not infer.
        let photo = InlineQueryResultPhoto::new(
            "id",
            "http://photo_url/".parse().unwrap(),
            "http://thumbnail_url/".parse().unwrap(),
        )
        .thumbnail_url("http://thumb_url/".parse().unwrap());
        assert_eq!(photo.thumbnail_url.to_string(), "http://thumb_url/");

        let location =
            InlineQueryResultLocation::new("id", "title", 55.75, 37.6173).horizontal_accuracy(10.5);
        assert_eq!(location.horizontal_accuracy, Some(10.5));
    }

    #[test]
    fn variant_tags_match_pinned_ir_consts() {
        // Hunt (codegen IR wire differential): all 20 InlineQueryResult
        // variants serialize the `type` constant their pinned Bot API
        // 10.5 IR element object declares. Cached/non-cached pairs
        // share wire tags, so 20 elements collapse to 13 distinct
        // tags. Each serialized form must also deserialize back and
        // re-serialize to the same tag.
        use crate::types::FileId;

        let fid = || FileId("fixture".to_owned());
        let url = || "https://example.com/x".parse::<Url>().unwrap();
        let mime = || "video/mp4".parse::<Mime>().unwrap();
        let variants: Vec<(&str, InlineQueryResult)> = vec![
            (
                "InlineQueryResultCachedAudio",
                InlineQueryResult::CachedAudio(InlineQueryResultCachedAudio::new("1", fid())),
            ),
            (
                "InlineQueryResultCachedDocument",
                InlineQueryResult::CachedDocument(InlineQueryResultCachedDocument::new(
                    "1",
                    "t",
                    fid(),
                )),
            ),
            (
                "InlineQueryResultCachedGif",
                InlineQueryResult::CachedGif(InlineQueryResultCachedGif::new("1", fid())),
            ),
            (
                "InlineQueryResultCachedMpeg4Gif",
                InlineQueryResult::CachedMpeg4Gif(InlineQueryResultCachedMpeg4Gif::new("1", fid())),
            ),
            (
                "InlineQueryResultCachedPhoto",
                InlineQueryResult::CachedPhoto(InlineQueryResultCachedPhoto::new("1", fid())),
            ),
            (
                "InlineQueryResultCachedSticker",
                InlineQueryResult::CachedSticker(InlineQueryResultCachedSticker::new("1", fid())),
            ),
            (
                "InlineQueryResultCachedVideo",
                InlineQueryResult::CachedVideo(InlineQueryResultCachedVideo::new("1", fid(), "t")),
            ),
            (
                "InlineQueryResultCachedVoice",
                InlineQueryResult::CachedVoice(InlineQueryResultCachedVoice::new("1", fid(), "t")),
            ),
            (
                "InlineQueryResultArticle",
                InlineQueryResult::Article(InlineQueryResultArticle::new(
                    "1",
                    "t",
                    InputMessageContent::Text(InputMessageContentText::new("x")),
                )),
            ),
            (
                "InlineQueryResultAudio",
                InlineQueryResult::Audio(InlineQueryResultAudio::new("1", url(), "t")),
            ),
            (
                "InlineQueryResultContact",
                InlineQueryResult::Contact(InlineQueryResultContact::new("1", "phone", "first")),
            ),
            (
                "InlineQueryResultGame",
                InlineQueryResult::Game(InlineQueryResultGame::new("1", "game")),
            ),
            (
                "InlineQueryResultDocument",
                InlineQueryResult::Document(InlineQueryResultDocument {
                    id: "1".to_owned(),
                    title: "t".to_owned(),
                    caption: None,
                    parse_mode: None,
                    caption_entities: None,
                    document_url: url(),
                    mime_type: mime(),
                    description: None,
                    reply_markup: None,
                    input_message_content: None,
                    thumbnail_url: None,
                    thumbnail_width: None,
                    thumbnail_height: None,
                }),
            ),
            (
                "InlineQueryResultGif",
                InlineQueryResult::Gif(InlineQueryResultGif::new("1", url(), url())),
            ),
            (
                "InlineQueryResultLocation",
                InlineQueryResult::Location(InlineQueryResultLocation::new("1", "t", 0.0, 0.0)),
            ),
            (
                "InlineQueryResultMpeg4Gif",
                InlineQueryResult::Mpeg4Gif(InlineQueryResultMpeg4Gif::new("1", url(), url())),
            ),
            (
                "InlineQueryResultPhoto",
                InlineQueryResult::Photo(InlineQueryResultPhoto::new("1", url(), url())),
            ),
            (
                "InlineQueryResultVenue",
                InlineQueryResult::Venue(InlineQueryResultVenue::new("1", 0.0, 0.0, "t", "addr")),
            ),
            (
                "InlineQueryResultVideo",
                InlineQueryResult::Video(InlineQueryResultVideo::new(
                    "1",
                    url(),
                    mime(),
                    url(),
                    "t",
                )),
            ),
            (
                "InlineQueryResultVoice",
                InlineQueryResult::Voice(InlineQueryResultVoice::new("1", url(), "t")),
            ),
        ];
        assert_eq!(variants.len(), 20);

        let ir: serde_json::Value =
            serde_json::from_str(include_str!("../codegen/bot_api_ir.json")).unwrap();
        let objects = ir["objects"].as_array().unwrap();
        let union = objects.iter().find(|o| o["name"] == "InlineQueryResult").expect("union in IR");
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
        assert_eq!(expected.len(), 20, "IR InlineQueryResult element count changed");

        let mut actual_tags = std::collections::BTreeSet::new();
        for (element_name, result) in &variants {
            let value = serde_json::to_value(result).unwrap();
            let tag = value["type"].as_str().expect("serialized type tag").to_owned();
            assert_eq!(
                Some(tag.as_str()),
                expected.get(*element_name).copied(),
                "{element_name} tag must match pinned IR default"
            );
            actual_tags.insert(tag.clone());
            let back: InlineQueryResult = serde_json::from_value(value).unwrap();
            let value2 = serde_json::to_value(&back).unwrap();
            assert_eq!(
                value2["type"].as_str().unwrap(),
                tag.as_str(),
                "{element_name} round-trip tag changed"
            );
        }
        let expected_tags: std::collections::BTreeSet<&str> = expected.values().copied().collect();
        assert_eq!(actual_tags.len(), 13, "20 IR elements must collapse to 13 wire tags");
        assert_eq!(
            actual_tags.iter().map(String::as_str).collect::<std::collections::BTreeSet<_>>(),
            expected_tags
        );
    }
}
