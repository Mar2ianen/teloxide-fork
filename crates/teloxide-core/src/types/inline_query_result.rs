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
