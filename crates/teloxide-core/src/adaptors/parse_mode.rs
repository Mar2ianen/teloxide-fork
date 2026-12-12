use std::future::IntoFuture;

use url::Url;

use super::parse_mode_policy::should_apply_default;

use crate::{
    payloads::{
        AnswerInlineQuery, AnswerWebAppQuery, CopyMessage, EditEphemeralMessageCaption,
        EditEphemeralMessageMedia, EditEphemeralMessageText, EditMessageCaption,
        EditMessageCaptionInline, EditMessageChecklist, EditMessageMedia, EditMessageMediaInline,
        EditMessageText, EditMessageTextInline, EditStory, GiftPremiumSubscription, PostStory,
        SavePreparedInlineMessage, SendAnimation, SendAudio, SendChecklist, SendDocument, SendGift,
        SendGiftChat, SendLivePhoto, SendMediaGroup, SendMessage, SendMessageDraft, SendPaidMedia,
        SendPhoto, SendPoll, SendSharedWidget, SendVideo, SendVoice, SendWidget, VerifyChat,
        VerifyUser,
    },
    prelude::Requester,
    requests::{HasPayload, Output, Request},
    types::*,
};

/// Default parse mode adaptor, see
/// [`RequesterExt::parse_mode`](crate::requests::RequesterExt::parse_mode).
///
/// For `answer_guest_query`, the default is applied when constructing the
/// request so the inner request need not implement `Clone`. If you replace its
/// result afterwards, set a mode or entities on the replacement explicitly;
/// neither send method reapplies the default.
#[derive(Clone, Debug)]
pub struct DefaultParseMode<B> {
    bot: B,
    mode: ParseMode,
}

/// Request returned by [`DefaultParseMode`] methods.
#[derive(Clone)]
pub struct DefaultParseModeRequest<R> {
    req: R,
    mode: ParseMode,
}

impl<B> DefaultParseMode<B> {
    /// Creates new [`DefaultParseMode`].
    ///
    /// Note: it's recommended to use [`RequesterExt::parse_mode`] instead.
    ///
    /// [`RequesterExt::parse_mode`]: crate::requests::RequesterExt::parse_mode
    pub fn new(bot: B, parse_mode: ParseMode) -> Self {
        Self { bot, mode: parse_mode }
    }

    /// Allows to access the inner bot.
    pub fn inner(&self) -> &B {
        &self.bot
    }

    /// Unwraps the inner bot.
    pub fn into_inner(self) -> B {
        self.bot
    }

    /// Returns currently used [`ParseMode`].
    pub fn parse_mode(&self) -> ParseMode {
        self.mode
    }
}

impl<R> Request for DefaultParseModeRequest<R>
where
    R: Request + Clone,
    R::Payload: VisitParseModes,
{
    type Err = R::Err;
    type Send = R::Send;
    type SendRef = R::Send;

    // Required methods
    fn send(mut self) -> Self::Send {
        self.req.payload_mut().visit_parse_modes(|mode| *mode = Some(self.mode));
        self.req.send()
    }

    fn send_ref(&self) -> Self::SendRef {
        // There is no other way to change the payload, given a `&self` :(
        self.clone().send()
    }
}

impl<R> IntoFuture for DefaultParseModeRequest<R>
where
    Self: Request,
{
    type Output = Result<Output<Self>, <Self as Request>::Err>;
    type IntoFuture = <Self as Request>::Send;

    fn into_future(self) -> Self::IntoFuture {
        self.send()
    }
}

impl<R> HasPayload for DefaultParseModeRequest<R>
where
    R: Request,
{
    type Payload = R::Payload;

    fn payload_mut(&mut self) -> &mut Self::Payload {
        self.req.payload_mut()
    }

    fn payload_ref(&self) -> &Self::Payload {
        self.req.payload_ref()
    }
}

macro_rules! f {
    ($m:ident $this:ident ($($arg:ident : $T:ty),*)) => {
        {
            let req = $this.inner().$m($($arg),*);
            DefaultParseModeRequest { req, mode: $this.mode }
        }
    };
}

macro_rules! fty {
    ($T:ident) => {
        DefaultParseModeRequest<B::$T>
    };
}

macro_rules! ftyid {
    ($T:ident) => {
        B::$T
    };
}

macro_rules! fid {
    ($m:ident $this:ident ($($arg:ident : $T:ty),*)) => {
        $this.inner().$m($($arg),*)
    };
}

impl<B> Requester for DefaultParseMode<B>
where
    B: Requester,
    B::SendMessage: Clone,
    B::SendMessageDraft: Clone,
    B::SendPhoto: Clone,
    B::VerifyChat: Clone,
    B::VerifyUser: Clone,
    B::SendSharedWidget: Clone,
    B::SendWidget: Clone,
    B::SendLivePhoto: Clone,
    B::SendVideo: Clone,
    B::SendAudio: Clone,
    B::SendDocument: Clone,
    B::SendAnimation: Clone,
    B::SendVoice: Clone,
    B::EditEphemeralMessageText: Clone,
    B::EditEphemeralMessageCaption: Clone,
    B::EditEphemeralMessageMedia: Clone,
    B::EditMessageText: Clone,
    B::EditMessageTextInline: Clone,
    B::EditMessageCaption: Clone,
    B::EditMessageCaptionInline: Clone,
    B::SendPoll: Clone,
    B::SendChecklist: Clone,
    B::CopyMessage: Clone,
    B::PostStory: Clone,
    B::EditStory: Clone,
    B::AnswerInlineQuery: Clone,
    B::AnswerWebAppQuery: Clone,
    B::SavePreparedInlineMessage: Clone,
    B::EditMessageMedia: Clone,
    B::EditMessageMediaInline: Clone,
    B::EditMessageChecklist: Clone,
    B::SendPaidMedia: Clone,
    B::SendMediaGroup: Clone,
    B::GiftPremiumSubscription: Clone,
    B::SendGift: Clone,
    B::SendGiftChat: Clone,
{
    type Err = B::Err;

    requester_forward! {
        send_message,
        send_message_draft,
        send_photo,
        verify_chat,
        verify_user,
        send_shared_widget,
        send_widget,
        send_live_photo,
        send_video,
        send_audio,
        send_document,
        send_animation,
        send_voice,
        send_poll,
        send_checklist,
        edit_ephemeral_message_text,
        edit_message_text,
        edit_message_text_inline,
        edit_ephemeral_message_caption,
        edit_message_caption,
        edit_message_caption_inline,
        edit_message_checklist,
        copy_message,
        post_story,
        edit_story,
        answer_inline_query,
        answer_web_app_query,
        save_prepared_inline_message,
        send_paid_media,
        send_media_group,
        edit_ephemeral_message_media,
        edit_message_media,
        edit_message_media_inline,
        gift_premium_subscription,
        send_gift,
        send_gift_chat,
        => f, fty
    }

    requester_forward! {
        get_me,
        log_out,
        close,
        get_updates,
        set_webhook,
        delete_webhook,
        get_webhook_info,
        forward_message,
        forward_messages,
        copy_messages,
        send_video_note,
        send_location,
        edit_message_live_location,
        edit_message_live_location_inline,
        stop_message_live_location,
        stop_message_live_location_inline,
        send_venue,
        send_contact,
        send_dice,
        send_chat_action,
        set_message_reaction,
        get_user_profile_photos,
        set_user_emoji_status,
        get_file,
        kick_chat_member,
        ban_chat_member,
        unban_chat_member,
        restrict_chat_member,
        promote_chat_member,
        set_chat_administrator_custom_title,
        ban_chat_sender_chat,
        unban_chat_sender_chat,
        set_chat_permissions,
        export_chat_invite_link,
        create_chat_invite_link,
        edit_chat_invite_link,
        create_chat_subscription_invite_link,
        edit_chat_subscription_invite_link,
        revoke_chat_invite_link,
        set_chat_photo,
        delete_chat_photo,
        set_chat_title,
        set_chat_description,
        pin_chat_message,
        unpin_chat_message,
        unpin_all_chat_messages,
        leave_chat,
        get_chat,
        get_chat_administrators,
        get_chat_members_count,
        get_chat_member_count,
        get_chat_member,
        set_chat_sticker_set,
        delete_chat_sticker_set,
        get_forum_topic_icon_stickers,
        create_forum_topic,
        edit_forum_topic,
        close_forum_topic,
        reopen_forum_topic,
        delete_forum_topic,
        unpin_all_forum_topic_messages,
        edit_general_forum_topic,
        close_general_forum_topic,
        reopen_general_forum_topic,
        hide_general_forum_topic,
        unhide_general_forum_topic,
        unpin_all_general_forum_topic_messages,
        answer_callback_query,
        get_user_chat_boosts,
        set_my_commands,
        get_business_connection,
        get_my_commands,
        set_my_name,
        get_my_name,
        set_my_description,
        get_my_description,
        set_my_short_description,
        get_my_short_description,
        set_chat_menu_button,
        get_chat_menu_button,
        set_my_default_administrator_rights,
        get_my_default_administrator_rights,
        delete_my_commands,
        edit_message_reply_markup,
        edit_message_reply_markup_inline,
        stop_poll,
        approve_suggested_post,
        decline_suggested_post,
        delete_message,
        delete_messages,
        send_sticker,
        get_sticker_set,
        get_custom_emoji_stickers,
        upload_sticker_file,
        create_new_sticker_set,
        add_sticker_to_set,
        set_sticker_position_in_set,
        delete_sticker_from_set,
        replace_sticker_in_set,
        set_sticker_set_thumbnail,
        set_custom_emoji_sticker_set_thumbnail,
        set_sticker_set_title,
        delete_sticker_set,
        set_sticker_emoji_list,
        set_sticker_keywords,
        set_sticker_mask_position,
        get_available_gifts,
        remove_user_verification,
        remove_chat_verification,
        read_business_message,
        delete_business_messages,
        set_business_account_name,
        set_business_account_username,
        set_business_account_bio,
        set_business_account_profile_photo,
        remove_business_account_profile_photo,
        set_business_account_gift_settings,
        get_business_account_star_balance,
        transfer_business_account_stars,
        get_business_account_gifts,
        convert_gift_to_stars,
        upgrade_gift,
        transfer_gift,
        delete_story,
        get_user_profile_audios,
        set_chat_member_tag,
        get_user_personal_chat_messages,
        get_managed_bot_token,
        replace_managed_bot_token,
        get_managed_bot_access_settings,
        set_managed_bot_access_settings,
        set_my_profile_photo,
        set_my_settings,
        remove_my_profile_photo,
        get_user_gifts,
        get_chat_gifts,
        repost_story,
        save_prepared_keyboard_button,
        delete_message_reaction,
        delete_all_message_reactions,
        send_invoice,
        create_invoice_link,
        answer_shipping_query,
        answer_pre_checkout_query,
        get_my_star_balance,
        get_star_transactions,
        refund_star_payment,
        edit_user_star_subscription,
        set_passport_data_errors,
        send_game,
        set_game_score,
        set_game_score_inline,
        get_game_high_scores,
        answer_chat_join_request_query,
        send_chat_join_request_web_app,
        edit_ephemeral_message_reply_markup,
        delete_ephemeral_message,
        send_rich_message,
        answer_widget_query,
        edit_message_widget_data,
        edit_message_widget_data_inline,
        edit_shared_widget_data,
        get_chat_share_theme_backdrops,
        get_unique_gift,
        delete_business_account_gift,
        send_rich_message_draft,
        approve_chat_join_request,
        decline_chat_join_request
        => fid, ftyid
    }

    type AnswerGuestQuery = B::AnswerGuestQuery;

    fn answer_guest_query<G>(
        &self,
        guest_query_id: G,
        mut result: InlineQueryResult,
    ) -> Self::AnswerGuestQuery
    where
        G: Into<String>,
    {
        visit_parse_modes_in_inline_query_result(&mut result, &mut |mode| *mode = Some(self.mode));
        self.inner().answer_guest_query(guest_query_id, result)
    }
}

download_forward! {
    B
    DefaultParseMode<B>
    { this => this.inner() }
}

// Visit sites eligible for an adaptor default. Some(empty) is still explicit.
trait VisitParseModes {
    fn visit_parse_modes(&mut self, visitor: impl FnMut(&mut Option<ParseMode>));
}

macro_rules! impl_visit_parse_modes {
    (
        $(
            $T:ty => [
                $(
                    $field:ident => $entities:ident
                ),*
            ]
            ,
        )*
    ) => {
        $(
            impl VisitParseModes for $T {
                fn visit_parse_modes(&mut self, mut visitor: impl FnMut(&mut Option<ParseMode>)) {
                    $(
                        visit_if_default_needed(&mut self.$field, self.$entities.is_some(), &mut visitor);
                    )*
                }
            }
        )*
    }
}

impl_visit_parse_modes! {
    SendMessage => [parse_mode => entities],
    SendMessageDraft => [parse_mode => entities],
    SendPhoto => [parse_mode => caption_entities],
    VerifyChat => [custom_description_parse_mode => custom_description_entities],
    VerifyUser => [custom_description_parse_mode => custom_description_entities],
    SendSharedWidget => [parse_mode => caption_entities],
    SendWidget => [parse_mode => caption_entities],
    SendLivePhoto => [parse_mode => caption_entities],
    SendVideo => [parse_mode => caption_entities],
    SendAudio => [parse_mode => caption_entities],
    SendDocument => [parse_mode => caption_entities],
    SendAnimation => [parse_mode => caption_entities],
    SendVoice => [parse_mode => caption_entities],
    EditEphemeralMessageText => [parse_mode => entities],
    EditEphemeralMessageCaption => [parse_mode => caption_entities],
    EditMessageText => [parse_mode => entities],
    EditMessageTextInline => [parse_mode => entities],
    EditMessageCaption => [parse_mode => caption_entities],
    EditMessageCaptionInline => [parse_mode => caption_entities],
    SendPaidMedia => [parse_mode => caption_entities],
    GiftPremiumSubscription => [text_parse_mode => text_entities],
    SendGift => [text_parse_mode => text_entities],
    SendGiftChat => [text_parse_mode => text_entities],
    // FIXME: check if `parse_mode` changes anything if `.caption` is not set
    //        (and if it does, maybe not call visitor if `self.caption.is_none()`)
    CopyMessage => [parse_mode => caption_entities],
    PostStory => [parse_mode => caption_entities],
    EditStory => [parse_mode => caption_entities],
    // `question_parse_mode` is deliberately not visited: the Bot API
    // restricts poll-question parsing to custom-emoji entities, so an
    // arbitrary adaptor default (HTML, MarkdownV2, ...) could produce
    // entities Telegram rejects for the question. `description` and
    // `explanation` have no such restriction and are visited independently,
    // mirroring the per-field checklist handling below.
    SendPoll => [
        explanation_parse_mode => explanation_entities,
        description_parse_mode => description_entities
    ],
}

impl VisitParseModes for AnswerInlineQuery {
    fn visit_parse_modes(&mut self, mut visitor: impl FnMut(&mut Option<ParseMode>)) {
        self.results
            .iter_mut()
            .for_each(|result| visit_parse_modes_in_inline_query_result(result, &mut visitor))
    }
}

impl VisitParseModes for AnswerWebAppQuery {
    fn visit_parse_modes(&mut self, mut visitor: impl FnMut(&mut Option<ParseMode>)) {
        visit_parse_modes_in_inline_query_result(&mut self.result, &mut visitor);
    }
}

impl VisitParseModes for SavePreparedInlineMessage {
    fn visit_parse_modes(&mut self, mut visitor: impl FnMut(&mut Option<ParseMode>)) {
        visit_parse_modes_in_inline_query_result(&mut self.result, &mut visitor);
    }
}

impl VisitParseModes for SendMediaGroup {
    fn visit_parse_modes(&mut self, mut visitor: impl FnMut(&mut Option<ParseMode>)) {
        self.media
            .iter_mut()
            .for_each(|media| visit_parse_modes_in_media_group_item(media, &mut visitor))
    }
}

impl VisitParseModes for EditEphemeralMessageMedia {
    fn visit_parse_modes(&mut self, mut visitor: impl FnMut(&mut Option<ParseMode>)) {
        visit_parse_modes_in_input_media(&mut self.media, &mut visitor);
    }
}

impl VisitParseModes for EditMessageMedia {
    fn visit_parse_modes(&mut self, mut visitor: impl FnMut(&mut Option<ParseMode>)) {
        visit_parse_modes_in_input_media(&mut self.media, &mut visitor);
    }
}

impl VisitParseModes for EditMessageMediaInline {
    fn visit_parse_modes(&mut self, mut visitor: impl FnMut(&mut Option<ParseMode>)) {
        visit_parse_modes_in_input_media(&mut self.media, &mut visitor);
    }
}

impl VisitParseModes for EditMessageChecklist {
    fn visit_parse_modes(&mut self, mut visitor: impl FnMut(&mut Option<ParseMode>)) {
        self.checklist.visit_parse_modes(&mut visitor);
    }
}

impl VisitParseModes for SendChecklist {
    fn visit_parse_modes(&mut self, mut visitor: impl FnMut(&mut Option<ParseMode>)) {
        self.checklist.visit_parse_modes(&mut visitor);
    }
}

impl VisitParseModes for InputChecklist {
    fn visit_parse_modes(&mut self, mut visitor: impl FnMut(&mut Option<ParseMode>)) {
        visit_if_default_needed(&mut self.parse_mode, self.title_entities.is_some(), &mut visitor);
        // Each task has its own parse mode/entities pair, visited
        // independently of the title (and of each other), mirroring
        // per-item media-group captions (#390 checklist slice).
        for task in &mut self.tasks {
            visit_if_default_needed(
                &mut task.parse_mode,
                task.text_entities.is_some(),
                &mut visitor,
            );
        }
    }
}

fn visit_if_default_needed(
    mode: &mut Option<ParseMode>,
    has_explicit_entities: bool,
    visitor: &mut impl FnMut(&mut Option<ParseMode>),
) {
    if should_apply_default(has_explicit_entities, mode.is_some()) {
        visitor(mode);
    }
}

fn visit_parse_modes_in_inline_query_result(
    result: &mut InlineQueryResult,
    visitor: &mut impl FnMut(&mut Option<ParseMode>),
) {
    use InlineQueryResult::*;

    let content = match result {
        CachedAudio(r) => r.input_message_content.as_deref_mut(),
        CachedDocument(r) => r.input_message_content.as_deref_mut(),
        CachedGif(r) => r.input_message_content.as_deref_mut(),
        CachedMpeg4Gif(r) => r.input_message_content.as_deref_mut(),
        CachedPhoto(r) => r.input_message_content.as_deref_mut(),
        CachedVideo(r) => r.input_message_content.as_deref_mut(),
        CachedVoice(r) => r.input_message_content.as_deref_mut(),
        Audio(r) => r.input_message_content.as_deref_mut(),
        Document(r) => r.input_message_content.as_deref_mut(),
        Gif(r) => r.input_message_content.as_deref_mut(),
        Mpeg4Gif(r) => r.input_message_content.as_deref_mut(),
        Photo(r) => r.input_message_content.as_deref_mut(),
        Video(r) => r.input_message_content.as_deref_mut(),
        Voice(r) => r.input_message_content.as_deref_mut(),
        CachedSticker(r) => r.input_message_content.as_deref_mut(),
        Contact(r) => r.input_message_content.as_deref_mut(),
        Location(r) => r.input_message_content.as_deref_mut(),
        Venue(r) => r.input_message_content.as_deref_mut(),
        Article(r) => Some(&mut r.input_message_content),
        Game(_) => None,
    };
    if let Some(content) = content {
        match content {
            InputMessageContent::Text(t) => {
                visit_if_default_needed(&mut t.parse_mode, t.entities.is_some(), visitor)
            }
            InputMessageContent::Widget(t) => {
                visit_if_default_needed(&mut t.parse_mode, t.caption_entities.is_some(), visitor)
            }
            InputMessageContent::SharedWidget(t) => {
                visit_if_default_needed(&mut t.parse_mode, t.caption_entities.is_some(), visitor)
            }
            InputMessageContent::Location(_)
            | InputMessageContent::Venue(_)
            | InputMessageContent::Contact(_)
            | InputMessageContent::Invoice(_)
            | InputMessageContent::Rich(_) => {}
        }
    }
    let (mode, has_explicit_entities) = match result {
        CachedAudio(r) => (&mut r.parse_mode, r.caption_entities.is_some()),
        CachedDocument(r) => (&mut r.parse_mode, r.caption_entities.is_some()),
        CachedGif(r) => (&mut r.parse_mode, r.caption_entities.is_some()),
        CachedMpeg4Gif(r) => (&mut r.parse_mode, r.caption_entities.is_some()),
        CachedPhoto(r) => (&mut r.parse_mode, r.caption_entities.is_some()),
        CachedVideo(r) => (&mut r.parse_mode, r.caption_entities.is_some()),
        CachedVoice(r) => (&mut r.parse_mode, r.caption_entities.is_some()),
        Audio(r) => (&mut r.parse_mode, r.caption_entities.is_some()),
        Document(r) => (&mut r.parse_mode, r.caption_entities.is_some()),
        Gif(r) => (&mut r.parse_mode, r.caption_entities.is_some()),
        Mpeg4Gif(r) => (&mut r.parse_mode, r.caption_entities.is_some()),
        Photo(r) => (&mut r.parse_mode, r.caption_entities.is_some()),
        Video(r) => (&mut r.parse_mode, r.caption_entities.is_some()),
        Voice(r) => (&mut r.parse_mode, r.caption_entities.is_some()),
        CachedSticker(_) | Article(_) | Contact(_) | Location(_) | Venue(_) | Game(_) => return,
    };
    visit_if_default_needed(mode, has_explicit_entities, visitor);
}

fn visit_parse_modes_in_input_media(
    media: &mut InputMedia,
    visitor: &mut impl FnMut(&mut Option<ParseMode>),
) {
    use InputMedia::*;

    let (mode, has_explicit_entities) = match media {
        Photo(m) => (&mut m.parse_mode, m.caption_entities.is_some()),
        Video(m) => (&mut m.parse_mode, m.caption_entities.is_some()),
        Animation(m) => (&mut m.parse_mode, m.caption_entities.is_some()),
        Audio(m) => (&mut m.parse_mode, m.caption_entities.is_some()),
        Document(m) => (&mut m.parse_mode, m.caption_entities.is_some()),
        LivePhoto(m) => (&mut m.parse_mode, m.caption_entities.is_some()),
    };

    visit_if_default_needed(mode, has_explicit_entities, visitor);
}

fn visit_parse_modes_in_media_group_item(
    media: &mut InputMediaGroupItem,
    visitor: &mut impl FnMut(&mut Option<ParseMode>),
) {
    use InputMediaGroupItem::*;

    let (mode, has_explicit_entities) = match media {
        Photo(m) => (&mut m.parse_mode, m.caption_entities.is_some()),
        Video(m) => (&mut m.parse_mode, m.caption_entities.is_some()),
        Audio(m) => (&mut m.parse_mode, m.caption_entities.is_some()),
        Document(m) => (&mut m.parse_mode, m.caption_entities.is_some()),
        LivePhoto(m) => (&mut m.parse_mode, m.caption_entities.is_some()),
    };

    visit_if_default_needed(mode, has_explicit_entities, visitor);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poll() -> SendPoll {
        let mut poll = SendPoll::new(
            ChatId(1),
            "question?",
            [InputPollOption::new("a"), InputPollOption::new("b")],
        );
        poll.description = Some("description".to_owned());
        poll.explanation = Some("explanation".to_owned());
        poll
    }

    #[test]
    fn send_poll_description_gets_default_but_question_is_left_alone() {
        let mut poll = poll();
        poll.visit_parse_modes(|mode| *mode = Some(ParseMode::Html));

        assert_eq!(poll.description_parse_mode, Some(ParseMode::Html));
        assert_eq!(poll.explanation_parse_mode, Some(ParseMode::Html));
        // Deliberately skipped: question parsing is custom-emoji-only.
        assert_eq!(poll.question_parse_mode, None);
    }

    #[test]
    fn send_poll_explicit_description_entities_or_mode_win_over_default() {
        let mut with_entities = poll();
        with_entities.description_entities = Some(Vec::new());
        with_entities.visit_parse_modes(|mode| *mode = Some(ParseMode::Html));
        assert_eq!(with_entities.description_parse_mode, None);
        assert_eq!(with_entities.explanation_parse_mode, Some(ParseMode::Html));

        let mut with_mode = poll();
        with_mode.description_parse_mode = Some(ParseMode::MarkdownV2);
        with_mode.visit_parse_modes(|mode| *mode = Some(ParseMode::Html));
        assert_eq!(with_mode.description_parse_mode, Some(ParseMode::MarkdownV2));
    }
}
