//! Additions to multiple [`payloads`].
//!
//! [`payloads`]: teloxide_core::payloads

use teloxide_core::{payloads::*, types::*};

macro_rules! impl_request_reply_ext {
    ($(($t:ty, $trait:path)),*) => {
        $(
            impl<T> RequestReplyExt<$t> for T
            where
                T: $trait
            {
                fn reply_to<M>(self, message_id: M) -> Self
                where
                    M: Into<MessageId>,
                    Self: Sized,
                {
                    self.reply_parameters(ReplyParameters::new(message_id.into()))
                }
            }
        )*
    };
}

macro_rules! impl_request_link_preview_ext {
    ($(($t:ty, $trait:path)),*) => {
        $(
            impl<T> RequestLinkPreviewExt<$t> for T
            where
                T: $trait
            {
                fn disable_link_preview(self, is_disabled: bool) -> Self
                where
                    Self: Sized
                {
                    let link_preview_options = LinkPreviewOptions {
                        is_disabled,
                        url: None,
                        prefer_small_media: false,
                        prefer_large_media: false,
                        show_above_text: false,
                    };
                    self.link_preview_options(link_preview_options)
                }
            }
        )*
    };
}

/// `.reply_to(msg)` syntax sugar for requests.
///
/// Only payloads whose generated setters expose `reply_parameters`
/// implement this trait; payloads without that field (e.g.
/// `SendChatAction`) intentionally do not:
///
/// ```compile_fail
/// # use teloxide::{prelude::*, types::ChatAction};
/// # let bot = teloxide::Bot::new("TOKEN");
/// let _ = bot.send_chat_action(teloxide::types::ChatId(1), ChatAction::Typing).reply_to(1);
/// ```
pub trait RequestReplyExt<P> {
    /// Replaces `.reply_parameters(ReplyParameters::new(msg.id))`
    /// with `.reply_to(msg.id)` or `.reply_to(msg)`
    fn reply_to<M>(self, message_id: M) -> Self
    where
        M: Into<MessageId>,
        Self: Sized;
}

/// `.disable_link_preview(is_disabled)` syntax sugar for requests.
pub trait RequestLinkPreviewExt<P> {
    /// Replaces
    /// `.link_preview_options(LinkPreviewOptions {
    ///     is_disabled: true,
    ///     url: None,
    ///     prefer_small_media: false,
    ///     prefer_large_media: false,
    ///     show_above_text: false
    /// };)`
    ///
    /// with `.disable_link_preview(true)`.
    fn disable_link_preview(self, is_disabled: bool) -> Self
    where
        Self: Sized;
}

// NOTE: struct in (struct, trait) is mandatory, as well as the blank <P>
// generic in Request*Ext traits.
// Or you will get `error[E0119]: conflicting implementations of trait`.
// This is a Rust issue. See:
// https://github.com/rust-lang/rust/issues/20400
// https://github.com/rust-lang/rfcs/pull/1672

impl_request_reply_ext! {
    (SendDice, SendDiceSetters),
    (SendInvoice, SendInvoiceSetters),
    (SendPoll, SendPollSetters),
    (SendContact, SendContactSetters),
    (SendGame, SendGameSetters),
    (SendVenue, SendVenueSetters),
    (SendLocation, SendLocationSetters),
    (CopyMessage, CopyMessageSetters),
    (SendMessage, SendMessageSetters),
    (SendSticker, SendStickerSetters),
    (SendMediaGroup, SendMediaGroupSetters),
    (SendAnimation, SendAnimationSetters),
    (SendVideoNote, SendVideoNoteSetters),
    (SendVideo, SendVideoSetters),
    (SendDocument, SendDocumentSetters),
    (SendAudio, SendAudioSetters),
    (SendVoice, SendVoiceSetters),
    (SendPhoto, SendPhotoSetters),
    (SendChecklist, SendChecklistSetters),
    (SendLivePhoto, SendLivePhotoSetters),
    (SendPaidMedia, SendPaidMediaSetters),
    (SendRichMessage, SendRichMessageSetters),
    (SendSharedWidget, SendSharedWidgetSetters),
    (SendWidget, SendWidgetSetters)
}

impl_request_link_preview_ext! {
    (SendMessage, SendMessageSetters),
    (EditMessageText, EditMessageTextSetters),
    (EditEphemeralMessageText, EditEphemeralMessageTextSetters),
    (EditMessageTextInline, EditMessageTextInlineSetters)
}

#[cfg(test)]
mod tests {
    use std::ops::Deref;

    use super::*;
    use teloxide_core::{prelude::*, Bot};

    #[test]
    fn test_reply_to() {
        let bot = Bot::new("TOKEN");

        let real_reply_req = bot
            .send_message("test")
            .chat_id(ChatId(1234))
            .reply_parameters(ReplyParameters::new(MessageId(1)));
        let sugar_reply_req = bot.send_message("test").chat_id(ChatId(1234)).reply_to(MessageId(1));

        assert_eq!(real_reply_req.deref(), sugar_reply_req.deref())
    }

    #[test]
    fn test_reply_to_multipart() {
        let bot = Bot::new("TOKEN");
        let document = InputFile::memory("hello world!");

        let real_reply_req = bot
            .send_document(document.clone())
            .chat_id(ChatId(1234))
            .reply_parameters(ReplyParameters::new(MessageId(1)));
        let sugar_reply_req =
            bot.send_document(document).chat_id(ChatId(1234)).reply_to(MessageId(1));

        assert_eq!(
            real_reply_req.deref().reply_parameters,
            sugar_reply_req.deref().reply_parameters
        )
    }

    #[test]
    #[cfg(feature = "trace-adaptor")]
    fn test_reply_to_adaptors() {
        use teloxide_core::{adaptors::trace::Settings, requests::HasPayload};

        let bot = Bot::new("TOKEN").trace(Settings::empty()).parse_mode(ParseMode::Html);

        let real_reply_req = bot
            .send_message("test")
            .chat_id(ChatId(1234))
            .reply_parameters(ReplyParameters::new(MessageId(1)));
        let sugar_reply_req = bot.send_message("test").chat_id(ChatId(1234)).reply_to(MessageId(1));

        assert_eq!(
            real_reply_req.payload_ref().payload_ref().reply_parameters,
            sugar_reply_req.payload_ref().payload_ref().reply_parameters
        )
    }

    #[test]
    fn test_disable_link_preview() {
        let link_preview_options = LinkPreviewOptions {
            is_disabled: true,
            url: None,
            prefer_small_media: false,
            prefer_large_media: false,
            show_above_text: false,
        };
        let bot = Bot::new("TOKEN");

        let real_link_req = bot
            .send_message("test")
            .chat_id(ChatId(1234))
            .link_preview_options(link_preview_options);
        let sugar_link_req =
            bot.send_message("test").chat_id(ChatId(1234)).disable_link_preview(true);

        assert_eq!(real_link_req.deref(), sugar_link_req.deref())
    }

    #[test]
    #[cfg(feature = "trace-adaptor")]
    fn test_disable_link_preview_adaptors() {
        use teloxide_core::{adaptors::trace::Settings, requests::HasPayload};

        let bot = Bot::new("TOKEN").trace(Settings::empty()).parse_mode(ParseMode::Html);

        let prior_options = [
            None,
            Some(LinkPreviewOptions {
                is_disabled: false,
                url: Some("https://example.com/preview".to_owned()),
                prefer_small_media: true,
                prefer_large_media: false,
                show_above_text: false,
            }),
            Some(LinkPreviewOptions {
                is_disabled: true,
                url: None,
                prefer_small_media: false,
                prefer_large_media: true,
                show_above_text: true,
            }),
        ];
        for (case, prior) in prior_options.into_iter().enumerate() {
            for is_disabled in [true, false] {
                let mut request = bot.send_message("test").chat_id(ChatId(1234));
                if let Some(prior) = prior.clone() {
                    request = request.link_preview_options(prior);
                }
                let request = request.disable_link_preview(is_disabled);
                let payload = request.payload_ref().payload_ref();
                assert_eq!(
                    payload.link_preview_options,
                    Some(LinkPreviewOptions {
                        is_disabled,
                        url: None,
                        prefer_small_media: false,
                        prefer_large_media: false,
                        show_above_text: false,
                    }),
                    "case {case}, is_disabled={is_disabled}",
                );

                let expected = if is_disabled {
                    serde_json::json!({"is_disabled": true})
                } else {
                    serde_json::json!({})
                };
                let wire = serde_json::to_value(payload).unwrap();
                assert_eq!(wire["link_preview_options"], expected, "case {case}: {wire}");
            }
        }
    }
    #[test]
    fn test_reply_to_rich_checklist_live_photo_paid_and_widget_families() {
        let bot = Bot::new("TOKEN");
        let reply = ReplyParameters::new(MessageId(1));

        let rich = || InputRichMessage::html("<p>x</p>");
        assert_eq!(
            bot.send_rich_message(rich())
                .chat_id(ChatId(1))
                .reply_parameters(reply.clone())
                .deref()
                .reply_parameters,
            bot.send_rich_message(rich())
                .chat_id(ChatId(1))
                .reply_to(MessageId(1))
                .deref()
                .reply_parameters
        );

        let checklist = || InputChecklist {
            title: "t".into(),
            title_entities: None,
            parse_mode: None,
            tasks: vec![InputChecklistTask {
                id: ChecklistTaskId(1),
                text: "task".into(),
                parse_mode: None,
                text_entities: None,
            }],
            others_can_add_tasks: false,
            others_can_mark_tasks_as_done: false,
        };
        let business = BusinessConnectionId("bc".into());
        assert_eq!(
            bot.send_checklist(business.clone(), ChatId(1), checklist())
                .reply_parameters(reply.clone())
                .deref()
                .reply_parameters,
            bot.send_checklist(business, ChatId(1), checklist())
                .reply_to(MessageId(1))
                .deref()
                .reply_parameters
        );

        let live_photo = || {
            bot.send_live_photo(InputFile::memory(&b"video"[..]), InputFile::memory(&b"photo"[..]))
                .chat_id(ChatId(1))
        };
        assert_eq!(
            live_photo().reply_parameters(reply.clone()).deref().reply_parameters,
            live_photo().reply_to(MessageId(1)).deref().reply_parameters
        );

        let paid = || {
            bot.send_paid_media(
                ChatId(1),
                5,
                [InputPaidMedia::Photo(InputPaidMediaPhoto::new(InputFile::file_id("fid".into())))],
            )
        };
        assert_eq!(
            paid().reply_parameters(reply.clone()).deref().reply_parameters,
            paid().reply_to(MessageId(1)).deref().reply_parameters
        );

        assert_eq!(
            bot.send_widget(ChatId(1), "<p>w</p>")
                .reply_parameters(reply.clone())
                .deref()
                .reply_parameters,
            bot.send_widget(ChatId(1), "<p>w</p>").reply_to(MessageId(1)).deref().reply_parameters
        );

        assert_eq!(
            bot.send_shared_widget(ChatId(1), "widget-id")
                .reply_parameters(reply)
                .deref()
                .reply_parameters,
            bot.send_shared_widget(ChatId(1), "widget-id")
                .reply_to(MessageId(1))
                .deref()
                .reply_parameters
        );
    }

    #[test]
    fn test_disable_link_preview_edit_families() {
        let bot = Bot::new("TOKEN");
        let options = LinkPreviewOptions {
            is_disabled: true,
            url: None,
            prefer_small_media: false,
            prefer_large_media: false,
            show_above_text: false,
        };

        assert_eq!(
            bot.edit_message_text_inline("inline-id", "text")
                .link_preview_options(options.clone())
                .deref()
                .link_preview_options,
            bot.edit_message_text_inline("inline-id", "text")
                .disable_link_preview(true)
                .deref()
                .link_preview_options
        );

        assert_eq!(
            bot.edit_ephemeral_message_text(ChatId(1), UserId(7), 42)
                .text("hi")
                .link_preview_options(options)
                .deref()
                .link_preview_options,
            bot.edit_ephemeral_message_text(ChatId(1), UserId(7), 42)
                .text("hi")
                .disable_link_preview(true)
                .deref()
                .link_preview_options
        );
    }
}
