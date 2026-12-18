use crate::{
    payloads,
    requests::Payload,
    types::{InputFile, InputFileLike, InputMediaGroupItem, InputPaidMedia, InputSticker},
};

/// Payloads that need to be sent as `multipart/form-data` because they contain
/// files inside.
pub trait MultipartPayload: Payload {
    /// Optionally supplies a request-local snapshot for multipart encoding.
    ///
    /// The snapshot supplies both serialized fields and attachments. It is
    /// not revalidated, so it must preserve the validated values, attachment
    /// sources and filenames. Only form-local attachment identifiers may
    /// change. The default retains the original multipart behavior.
    fn prepare_multipart(&self) -> Option<Self>
    where
        Self: Sized,
    {
        None
    }

    fn copy_files(&self, into: &mut dyn FnMut(InputFile));

    fn move_files(&mut self, into: &mut dyn FnMut(InputFile));

    /// Visits uploadable files only. The default filters the public file
    /// traversal.
    fn copy_attachments(&self, into: &mut dyn FnMut(InputFile)) {
        self.copy_files(&mut |file| {
            if file.needs_attach() {
                into(file);
            }
        });
    }

    /// Moves uploadable files only. The default filters the public file
    /// traversal.
    fn move_attachments(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.move_files(&mut |file| {
            if file.needs_attach() {
                into(file);
            }
        });
    }
}

pub(crate) fn prepare_occurrences<'a, T: Clone>(
    value: &'a T,
    scan: impl FnOnce(&'a T, &mut dyn FnMut(&'a InputFile)) -> bool,
    bind: impl FnOnce(&mut T, &mut dyn FnMut(&mut InputFile)),
) -> Option<T> {
    // Includes every legal media group (10 × 3), paid-media group, and
    // initial sticker list (50). Larger supported payloads still use a
    // checked typed snapshot.
    let mut seen = [""; 50];
    let mut len = 0;
    let mut needs_snapshot = false;
    let supported = scan(value, &mut |file| {
        if !file.needs_attach() || needs_snapshot {
            return;
        }
        let id = file.id();
        if len == seen.len() || seen[..len].contains(&id) {
            needs_snapshot = true;
        } else {
            seen[len] = id;
            len += 1;
        }
    });
    if !supported || !needs_snapshot {
        return None;
    }
    let mut snapshot = value.clone();
    let mut ordinal = 0;
    bind(&mut snapshot, &mut |file| {
        if file.needs_attach() {
            file.bind_multipart_occurrence(ordinal);
            ordinal += 1;
        }
    });
    Some(snapshot)
}

macro_rules! prepare_typed_fields {
    ($field:ident) => {
        fn prepare_multipart(&self) -> Option<Self> {
            prepare_occurrences(
                self,
                |value, visit| value.$field.visit_file_refs(visit),
                |value, visit| value.$field.visit_files_mut(visit),
            )
        }
    };
}

impl MultipartPayload for payloads::SendPaidMedia {
    prepare_typed_fields!(media);

    fn copy_files(&self, into: &mut dyn FnMut(InputFile)) {
        self.media.iter().flat_map(InputPaidMedia::files).for_each(|f| f.copy_into(false, into))
    }

    fn move_files(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.media
            .iter_mut()
            .flat_map(InputPaidMedia::files_mut)
            .for_each(|f| f.move_into(false, into))
    }

    fn copy_attachments(&self, into: &mut dyn FnMut(InputFile)) {
        self.media.iter().flat_map(InputPaidMedia::files).for_each(|f| f.copy_into(true, into))
    }

    fn move_attachments(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.media
            .iter_mut()
            .flat_map(InputPaidMedia::files_mut)
            .for_each(|f| f.move_into(true, into))
    }
}

impl MultipartPayload for payloads::SendMediaGroup {
    prepare_typed_fields!(media);

    fn copy_files(&self, into: &mut dyn FnMut(InputFile)) {
        self.media
            .iter()
            .flat_map(InputMediaGroupItem::files)
            .for_each(|f| f.copy_into(false, into))
    }

    fn move_files(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.media
            .iter_mut()
            .flat_map(InputMediaGroupItem::files_mut)
            .for_each(|f| f.move_into(false, into))
    }

    fn copy_attachments(&self, into: &mut dyn FnMut(InputFile)) {
        self.media.iter().flat_map(InputMediaGroupItem::files).for_each(|f| f.copy_into(true, into))
    }

    fn move_attachments(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.media
            .iter_mut()
            .flat_map(InputMediaGroupItem::files_mut)
            .for_each(|f| f.move_into(true, into))
    }
}

impl MultipartPayload for payloads::EditMessageMedia {
    prepare_typed_fields!(media);

    fn copy_files(&self, into: &mut dyn FnMut(InputFile)) {
        self.media.files().for_each(|f| f.copy_into(false, into))
    }

    fn move_files(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.media.files_mut().for_each(|f| f.move_into(false, into))
    }

    fn copy_attachments(&self, into: &mut dyn FnMut(InputFile)) {
        self.media.files().for_each(|f| f.copy_into(true, into))
    }

    fn move_attachments(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.media.files_mut().for_each(|f| f.move_into(true, into))
    }
}

impl MultipartPayload for payloads::EditMessageMediaInline {
    prepare_typed_fields!(media);

    fn copy_files(&self, into: &mut dyn FnMut(InputFile)) {
        self.media.files().for_each(|f| f.copy_into(false, into))
    }

    fn move_files(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.media.files_mut().for_each(|f| f.move_into(false, into))
    }

    fn copy_attachments(&self, into: &mut dyn FnMut(InputFile)) {
        self.media.files().for_each(|f| f.copy_into(true, into))
    }

    fn move_attachments(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.media.files_mut().for_each(|f| f.move_into(true, into))
    }
}

impl MultipartPayload for payloads::CreateNewStickerSet {
    prepare_typed_fields!(stickers);

    fn copy_files(&self, into: &mut dyn FnMut(InputFile)) {
        self.stickers
            .iter()
            .for_each(|InputSticker { sticker: f, .. }: &InputSticker| f.copy_into(false, into))
    }

    fn move_files(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.stickers
            .iter_mut()
            .for_each(|InputSticker { sticker: f, .. }: &mut InputSticker| f.move_into(false, into))
    }

    fn copy_attachments(&self, into: &mut dyn FnMut(InputFile)) {
        self.stickers
            .iter()
            .for_each(|InputSticker { sticker: f, .. }: &InputSticker| f.copy_into(true, into))
    }

    fn move_attachments(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.stickers
            .iter_mut()
            .for_each(|InputSticker { sticker: f, .. }: &mut InputSticker| f.move_into(true, into))
    }
}

impl MultipartPayload for payloads::SendPoll {
    fn copy_files(&self, into: &mut dyn FnMut(InputFile)) {
        if let Some(media) = &self.media {
            media.files().for_each(|file| file.copy_into(false, into));
        }
        if let Some(media) = &self.explanation_media {
            media.files().for_each(|file| file.copy_into(false, into));
        }
        for option in &self.options {
            if let Some(media) = &option.media {
                media.files().for_each(|file| file.copy_into(false, into));
            }
        }
    }

    fn move_files(&mut self, into: &mut dyn FnMut(InputFile)) {
        if let Some(media) = &mut self.media {
            media.files_mut().for_each(|file| file.move_into(false, into));
        }
        if let Some(media) = &mut self.explanation_media {
            media.files_mut().for_each(|file| file.move_into(false, into));
        }
        for option in &mut self.options {
            if let Some(media) = &mut option.media {
                media.files_mut().for_each(|file| file.move_into(false, into));
            }
        }
    }

    fn copy_attachments(&self, into: &mut dyn FnMut(InputFile)) {
        if let Some(media) = &self.media {
            media.files().for_each(|file| file.copy_into(true, into));
        }
        if let Some(media) = &self.explanation_media {
            media.files().for_each(|file| file.copy_into(true, into));
        }
        for option in &self.options {
            if let Some(media) = &option.media {
                media.files().for_each(|file| file.copy_into(true, into));
            }
        }
    }

    fn move_attachments(&mut self, into: &mut dyn FnMut(InputFile)) {
        if let Some(media) = &mut self.media {
            media.files_mut().for_each(|file| file.move_into(true, into));
        }
        if let Some(media) = &mut self.explanation_media {
            media.files_mut().for_each(|file| file.move_into(true, into));
        }
        for option in &mut self.options {
            if let Some(media) = &mut option.media {
                media.files_mut().for_each(|file| file.move_into(true, into));
            }
        }
    }
}

impl MultipartPayload for payloads::PostStory {
    fn copy_files(&self, into: &mut dyn FnMut(InputFile)) {
        self.content.files().for_each(|file| file.copy_into(false, into));
    }

    fn move_files(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.content.files_mut().for_each(|file| file.move_into(false, into));
    }

    fn copy_attachments(&self, into: &mut dyn FnMut(InputFile)) {
        self.content.files().for_each(|file| file.copy_into(true, into));
    }

    fn move_attachments(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.content.files_mut().for_each(|file| file.move_into(true, into));
    }
}

impl MultipartPayload for payloads::EditStory {
    fn copy_files(&self, into: &mut dyn FnMut(InputFile)) {
        self.content.files().for_each(|file| file.copy_into(false, into));
    }

    fn move_files(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.content.files_mut().for_each(|file| file.move_into(false, into));
    }

    fn copy_attachments(&self, into: &mut dyn FnMut(InputFile)) {
        self.content.files().for_each(|file| file.copy_into(true, into));
    }

    fn move_attachments(&mut self, into: &mut dyn FnMut(InputFile)) {
        self.content.files_mut().for_each(|file| file.move_into(true, into));
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        payloads::{
            AnswerGuestQuery, AnswerInlineQuery, AnswerWebAppQuery, EditStory, PostStory,
            SavePreparedInlineMessage, SendPoll, SendRichMessage, SendRichMessageSetters,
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
    fn nested_rich_results_skip_remote_media_but_keep_upload_order() {
        let local = |bytes: &'static [u8]| InputFile::memory(bytes);
        let remote = InputFile::file_id("stored".to_owned().into());
        let make_result = |id: &str, media| {
            InlineQueryResult::Article(InlineQueryResultArticle::new(
                id,
                "Rich",
                InputMessageContent::Rich(InputRichMessageContent::new(InputRichMessage::blocks(
                    [InputRichBlock::Photo(InputRichBlockPhoto {
                        photo: InputMediaPhoto::new(media),
                        caption: None,
                    })],
                ))),
            ))
        };
        let mut payload = AnswerInlineQuery::new(
            InlineQueryId("query".to_owned()),
            [
                make_result("first", local(b"first")),
                make_result("stored", remote),
                make_result("last", local(b"last")),
            ],
        );
        let _ = serde_json::to_value(&payload).unwrap();
        let mut public = Vec::new();
        payload.copy_files(&mut |file| public.push(file));
        let expected = vec![public[0].clone(), public[2].clone()];
        assert_eq!(public.len(), 3);
        assert_eq!(serde_json::to_value(&public[1]).unwrap(), "stored");
        let mut copied = Vec::new();
        payload.copy_attachments(&mut |file| copied.push(file));
        let mut moved = Vec::new();
        payload.move_attachments(&mut |file| moved.push(file));
        assert_eq!(copied, expected);
        assert_eq!(moved, expected);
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
}
