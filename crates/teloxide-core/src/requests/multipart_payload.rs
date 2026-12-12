use crate::{
    payloads,
    requests::Payload,
    types::{InputFile, InputFileLike, InputMedia, InputPaidMedia, InputSticker},
};

/// Payloads that need to be sent as `multipart/form-data` because they contain
/// files inside.
pub trait MultipartPayload: Payload {
    fn copy_files(&self, into: &mut dyn FnMut(InputFile));

    fn move_files(&mut self, into: &mut dyn FnMut(InputFile));

    /// Like [`Self::copy_files`], but only reports files that need a
    /// multipart attachment; remote files (URL/file-id) are skipped
    /// without being cloned. Serialization should prefer this traversal
    /// when it only needs attachable files. The default implementation
    /// filters `copy_files`, preserving behaviour for downstream
    /// implementors that do not override it.
    fn copy_attachments(&self, into: &mut dyn FnMut(InputFile)) {
        self.copy_files(&mut |file| {
            if file.needs_attach() {
                into(file);
            }
        })
    }

    /// Like [`Self::move_files`], but only reports attachments. The
    /// default implementation filters `move_files`.
    fn move_attachments(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.move_files(&mut |file| {
            if file.needs_attach() {
                into(file);
            }
        })
    }
}

impl MultipartPayload for payloads::SendPaidMedia {
    fn copy_files(&self, into: &mut dyn FnMut(InputFile)) {
        self.media.iter().flat_map(InputPaidMedia::files).for_each(|f| f.copy_into(into))
    }

    fn move_files(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.media.iter_mut().flat_map(InputPaidMedia::files_mut).for_each(|f| f.move_into(into))
    }

    fn copy_attachments(&self, into: &mut dyn FnMut(InputFile)) {
        self.media.iter().flat_map(InputPaidMedia::files).for_each(|f| f.copy_attachment_into(into))
    }

    fn move_attachments(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.media
            .iter_mut()
            .flat_map(InputPaidMedia::files_mut)
            .for_each(|f| f.move_attachment_into(into))
    }
}

impl MultipartPayload for payloads::SendMediaGroup {
    fn copy_files(&self, into: &mut dyn FnMut(InputFile)) {
        self.media.iter().flat_map(InputMedia::files).for_each(|f| f.copy_into(into))
    }

    fn move_files(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.media.iter_mut().flat_map(InputMedia::files_mut).for_each(|f| f.move_into(into))
    }

    fn copy_attachments(&self, into: &mut dyn FnMut(InputFile)) {
        self.media.iter().flat_map(InputMedia::files).for_each(|f| f.copy_attachment_into(into))
    }

    fn move_attachments(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.media
            .iter_mut()
            .flat_map(InputMedia::files_mut)
            .for_each(|f| f.move_attachment_into(into))
    }
}

impl MultipartPayload for payloads::EditMessageMedia {
    fn copy_files(&self, into: &mut dyn FnMut(InputFile)) {
        self.media.files().for_each(|f| f.copy_into(into))
    }

    fn move_files(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.media.files_mut().for_each(|f| f.move_into(into))
    }

    fn copy_attachments(&self, into: &mut dyn FnMut(InputFile)) {
        self.media.files().for_each(|f| f.copy_attachment_into(into))
    }

    fn move_attachments(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.media.files_mut().for_each(|f| f.move_attachment_into(into))
    }
}

impl MultipartPayload for payloads::EditMessageMediaInline {
    fn copy_files(&self, into: &mut dyn FnMut(InputFile)) {
        self.media.files().for_each(|f| f.copy_into(into))
    }

    fn move_files(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.media.files_mut().for_each(|f| f.move_into(into))
    }

    fn copy_attachments(&self, into: &mut dyn FnMut(InputFile)) {
        self.media.files().for_each(|f| f.copy_attachment_into(into))
    }

    fn move_attachments(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.media.files_mut().for_each(|f| f.move_attachment_into(into))
    }
}

impl MultipartPayload for payloads::CreateNewStickerSet {
    fn copy_files(&self, into: &mut dyn FnMut(InputFile)) {
        self.stickers
            .iter()
            .for_each(|InputSticker { sticker: f, .. }: &InputSticker| f.copy_into(into))
    }

    fn move_files(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.stickers
            .iter_mut()
            .for_each(|InputSticker { sticker: f, .. }: &mut InputSticker| f.move_into(into))
    }

    fn copy_attachments(&self, into: &mut dyn FnMut(InputFile)) {
        self.stickers
            .iter()
            .for_each(|InputSticker { sticker: f, .. }: &InputSticker| f.copy_attachment_into(into))
    }

    fn move_attachments(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.stickers.iter_mut().for_each(|InputSticker { sticker: f, .. }: &mut InputSticker| {
            f.move_attachment_into(into)
        })
    }
}

impl MultipartPayload for payloads::SendPoll {
    fn copy_files(&self, into: &mut dyn FnMut(InputFile)) {
        if let Some(media) = &self.media {
            media.files().for_each(|file| file.copy_into(into));
        }
        if let Some(media) = &self.explanation_media {
            media.files().for_each(|file| file.copy_into(into));
        }
        for option in &self.options {
            if let Some(media) = &option.media {
                media.files().for_each(|file| file.copy_into(into));
            }
        }
    }

    fn move_files(&mut self, into: &mut dyn FnMut(InputFile)) {
        if let Some(media) = &mut self.media {
            media.files_mut().for_each(|file| file.move_into(into));
        }
        if let Some(media) = &mut self.explanation_media {
            media.files_mut().for_each(|file| file.move_into(into));
        }
        for option in &mut self.options {
            if let Some(media) = &mut option.media {
                media.files_mut().for_each(|file| file.move_into(into));
            }
        }
    }

    fn copy_attachments(&self, into: &mut dyn FnMut(InputFile)) {
        if let Some(media) = &self.media {
            media.files().for_each(|file| file.copy_attachment_into(into));
        }
        if let Some(media) = &self.explanation_media {
            media.files().for_each(|file| file.copy_attachment_into(into));
        }
        for option in &self.options {
            if let Some(media) = &option.media {
                media.files().for_each(|file| file.copy_attachment_into(into));
            }
        }
    }

    fn move_attachments(&mut self, into: &mut dyn FnMut(InputFile)) {
        if let Some(media) = &mut self.media {
            media.files_mut().for_each(|file| file.move_attachment_into(into));
        }
        if let Some(media) = &mut self.explanation_media {
            media.files_mut().for_each(|file| file.move_attachment_into(into));
        }
        for option in &mut self.options {
            if let Some(media) = &mut option.media {
                media.files_mut().for_each(|file| file.move_attachment_into(into));
            }
        }
    }
}

impl MultipartPayload for payloads::PostStory {
    fn copy_files(&self, into: &mut dyn FnMut(InputFile)) {
        self.content.files().for_each(|file| file.copy_into(into));
    }

    fn move_files(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.content.files_mut().for_each(|file| file.move_into(into));
    }

    fn copy_attachments(&self, into: &mut dyn FnMut(InputFile)) {
        self.content.files().for_each(|file| file.copy_attachment_into(into));
    }

    fn move_attachments(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.content.files_mut().for_each(|file| file.move_attachment_into(into));
    }
}

impl MultipartPayload for payloads::EditStory {
    fn copy_files(&self, into: &mut dyn FnMut(InputFile)) {
        self.content.files().for_each(|file| file.copy_into(into));
    }

    fn move_files(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.content.files_mut().for_each(|file| file.move_into(into));
    }

    fn copy_attachments(&self, into: &mut dyn FnMut(InputFile)) {
        self.content.files().for_each(|file| file.copy_attachment_into(into));
    }

    fn move_attachments(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.content.files_mut().for_each(|file| file.move_attachment_into(into));
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        payloads::{
            AnswerGuestQuery, AnswerInlineQuery, AnswerWebAppQuery, EditStory, PostStory,
            SavePreparedInlineMessage, SendPhoto, SendPoll, SendRichMessage,
            SendRichMessageSetters,
        },
        requests::{MultipartPayload, MultipartRequest, Requester},
        types::{
            BusinessConnectionId, ChatId, InlineQueryId, InlineQueryResult,
            InlineQueryResultArticle, InputFile, InputMediaAnimation, InputMediaDocument,
            InputMediaLivePhoto, InputMediaPhoto, InputMediaSticker, InputMediaVideo,
            InputMessageContent, InputMessageContentText, InputPollMedia, InputPollOption,
            InputPollOptionMedia, InputRichBlock, InputRichBlockPhoto, InputRichMessage,
            InputRichMessageContent, InputRichMessageMedia, InputRichMessageMediaContent,
            InputStoryContent, InputStoryContentPhoto, InputStoryContentVideo, Seconds, StoryId,
            UserId,
        },
        Bot,
    };

    fn file() -> InputFile {
        InputFile::memory(vec![1_u8])
    }

    fn populated_poll() -> SendPoll {
        let options = vec![
            InputPollOption::new("sticker").media(InputPollOptionMedia::Sticker(
                InputMediaSticker { media: file(), emoji: None },
            )),
            InputPollOption::new("live")
                .media(InputPollOptionMedia::LivePhoto(InputMediaLivePhoto::new(file(), file()))),
        ];

        let mut payload = SendPoll::new(ChatId(1), "question", options);
        payload.media = Some(InputPollMedia::Video(
            InputMediaVideo::new(file()).thumbnail(file()).cover(file()),
        ));
        payload.explanation_media =
            Some(InputPollMedia::Animation(InputMediaAnimation::new(file()).thumbnail(file())));
        payload
    }

    #[test]
    fn send_poll_collects_every_nested_attachment() {
        let mut payload = populated_poll();

        let mut copied = 0;
        payload.copy_files(&mut |_| copied += 1);
        assert_eq!(copied, 8);

        let mut moved = 0;
        payload.move_files(&mut |_| moved += 1);
        assert_eq!(moved, 8);
    }

    #[test]
    fn send_poll_uses_multipart_request() {
        fn assert_multipart(_: MultipartRequest<SendPoll>) {}

        let request = Bot::new("token").send_poll(
            ChatId(1),
            "question",
            vec![InputPollOption::new("one"), InputPollOption::new("two")],
        );

        assert_multipart(request);
    }

    #[test]
    fn story_payloads_collect_their_nested_attachment() {
        let mut post = PostStory::new(
            BusinessConnectionId("business".to_owned()),
            InputStoryContent::Photo(InputStoryContentPhoto { photo: file() }),
            Seconds::from_seconds(6 * 3600),
        );
        let mut copied = 0;
        post.copy_files(&mut |_| copied += 1);
        assert_eq!(copied, 1);
        let mut moved = 0;
        post.move_files(&mut |_| moved += 1);
        assert_eq!(moved, 1);

        let mut edit = EditStory::new(
            BusinessConnectionId("business".to_owned()),
            StoryId(1),
            InputStoryContent::Video(InputStoryContentVideo {
                video: file(),
                duration: None,
                cover_frame_timestamp: None,
                is_animation: None,
            }),
        );
        let mut copied = 0;
        edit.copy_files(&mut |_| copied += 1);
        assert_eq!(copied, 1);
        let mut moved = 0;
        edit.move_files(&mut |_| moved += 1);
        assert_eq!(moved, 1);
    }

    #[test]
    fn story_methods_use_multipart_requests() {
        fn assert_post(_: MultipartRequest<PostStory>) {}
        fn assert_edit(_: MultipartRequest<EditStory>) {}

        let bot = Bot::new("token");
        assert_post(bot.post_story(
            BusinessConnectionId("business".to_owned()),
            InputStoryContent::Photo(InputStoryContentPhoto { photo: file() }),
            Seconds::from_seconds(6 * 3600),
        ));
        assert_edit(bot.edit_story(
            BusinessConnectionId("business".to_owned()),
            StoryId(1),
            InputStoryContent::Video(InputStoryContentVideo {
                video: file(),
                duration: None,
                cover_frame_timestamp: None,
                is_animation: None,
            }),
        ));
    }
    fn rich_result(id: &str) -> InlineQueryResult {
        InlineQueryResult::Article(InlineQueryResultArticle::new(
            id,
            "Rich",
            InputMessageContent::Rich(InputRichMessageContent::new(InputRichMessage::blocks([
                InputRichBlock::Photo(InputRichBlockPhoto {
                    photo: InputMediaPhoto::new(file()),
                    caption: None,
                }),
            ]))),
        ))
    }

    #[test]
    fn inline_query_rich_content_collects_files_from_any_result() {
        fn assert_inline(_: MultipartRequest<AnswerInlineQuery>) {}
        fn assert_guest(_: MultipartRequest<AnswerGuestQuery>) {}
        fn assert_web_app(_: MultipartRequest<AnswerWebAppQuery>) {}
        fn assert_prepared(_: MultipartRequest<SavePreparedInlineMessage>) {}

        let first = InlineQueryResult::Article(InlineQueryResultArticle::new(
            "first",
            "First",
            InputMessageContent::Text(InputMessageContentText::new("text")),
        ));
        let mut inline = AnswerInlineQuery::new(
            InlineQueryId("query".to_owned()),
            [first, rich_result("second")],
        );
        let mut copied = 0;
        inline.copy_files(&mut |_| copied += 1);
        assert_eq!(copied, 1);
        let mut moved = 0;
        inline.move_files(&mut |_| moved += 1);
        assert_eq!(moved, 1);

        let guest = AnswerGuestQuery::new("guest", rich_result("guest"));
        let mut copied = 0;
        guest.copy_files(&mut |_| copied += 1);
        assert_eq!(copied, 1);

        let web_app = AnswerWebAppQuery::new("web-app", rich_result("web-app"));
        let mut copied = 0;
        web_app.copy_files(&mut |_| copied += 1);
        assert_eq!(copied, 1);

        let prepared = SavePreparedInlineMessage::new(UserId(1), rich_result("prepared"));
        let mut copied = 0;
        prepared.copy_files(&mut |_| copied += 1);
        assert_eq!(copied, 1);

        let bot = Bot::new("token");
        assert_inline(
            bot.answer_inline_query(InlineQueryId("query".to_owned()), [rich_result("inline")]),
        );
        assert_guest(bot.answer_guest_query("guest", rich_result("guest")));
        assert_web_app(bot.answer_web_app_query("web-app", rich_result("web-app")));
        assert_prepared(bot.save_prepared_inline_message(UserId(1), rich_result("prepared")));
    }

    #[test]
    fn send_rich_message_collects_nested_attachments_and_uses_multipart() {
        fn assert_multipart(_: MultipartRequest<SendRichMessage>) {}

        let rich = InputRichMessage::html(r#"<img src="tg://photo?id=cover">"#).media([
            InputRichMessageMedia::new(
                "cover",
                InputRichMessageMediaContent::Photo(crate::types::InputMediaPhoto::new(file())),
            ),
        ]);
        let mut payload = SendRichMessage::new(rich.clone()).chat_id(ChatId(1));

        let mut copied = 0;
        payload.copy_files(&mut |_| copied += 1);
        assert_eq!(copied, 1);

        let mut moved = 0;
        payload.move_files(&mut |_| moved += 1);
        assert_eq!(moved, 1);

        assert_multipart(Bot::new("token").send_rich_message(rich).chat_id(ChatId(1)));
    }

    #[test]
    fn send_rich_message_collects_top_level_document_attachments() {
        fn assert_multipart(_: MultipartRequest<SendRichMessage>) {}

        let rich = InputRichMessage::html(r#"<img src="tg://document?id=file">"#).media([
            InputRichMessageMedia::new(
                "file",
                InputRichMessageMediaContent::Document(
                    InputMediaDocument::new(file()).thumbnail(file()),
                ),
            ),
        ]);
        let payload = SendRichMessage::new(rich.clone()).chat_id(ChatId(1));

        let mut copied = 0;
        payload.copy_files(&mut |_| copied += 1);
        assert_eq!(copied, 2);

        assert_multipart(Bot::new("token").send_rich_message(rich).chat_id(ChatId(1)));
    }
    #[test]
    fn public_copy_files_still_visits_remote_files_but_attachments_skip_them() {
        // `copy_files`/`move_files` keep their public contract: every file
        // field is reported, including remote (URL/file-id) ones.
        let remote = SendPhoto::new(InputFile::file_id("fid".into()));
        let mut copied = 0;
        remote.copy_files(&mut |_| copied += 1);
        assert_eq!(copied, 1);

        let mut attachments = 0;
        remote.copy_attachments(&mut |_| attachments += 1);
        assert_eq!(attachments, 0);

        let mut remote =
            SendPhoto::new(InputFile::url("https://example.invalid/x".parse().unwrap()));
        let mut moved = 0;
        remote.move_files(&mut |_| moved += 1);
        assert_eq!(moved, 1);

        let mut remote = SendPhoto::new(InputFile::file_id("fid".into()));
        let mut attachments = 0;
        remote.move_attachments(&mut |_| attachments += 1);
        assert_eq!(attachments, 0);

        // Uploadable files are reported by both traversals.
        let local = SendPhoto::new(file());
        let mut attachments = 0;
        local.copy_attachments(&mut |_| attachments += 1);
        assert_eq!(attachments, 1);
    }

    #[test]
    fn handwritten_copy_files_still_visits_remote_files() {
        // Regression: handwritten MultipartPayload impls (SendPoll here)
        // must keep the public copy_files/move_files contract — every
        // file, including remote ones. Only the *_attachments traversals
        // skip remote files.
        let mut payload = SendPoll::new(
            ChatId(1),
            "question",
            vec![InputPollOption::new("remote").media(InputPollOptionMedia::Sticker(
                InputMediaSticker { media: InputFile::file_id("fid".into()), emoji: None },
            ))],
        );

        let mut copied = 0;
        payload.copy_files(&mut |_| copied += 1);
        assert_eq!(copied, 1);

        let mut attachments = 0;
        payload.copy_attachments(&mut |_| attachments += 1);
        assert_eq!(attachments, 0);

        let mut moved = 0;
        payload.move_files(&mut |_| moved += 1);
        assert_eq!(moved, 1);
    }

    #[test]
    fn attachments_collect_every_nested_uploadable_file() {
        let mut payload = populated_poll();

        let mut copied = 0;
        payload.copy_attachments(&mut |_| copied += 1);
        assert_eq!(copied, 8);

        let mut moved = 0;
        payload.move_attachments(&mut |_| moved += 1);
        assert_eq!(moved, 8);
    }
}
