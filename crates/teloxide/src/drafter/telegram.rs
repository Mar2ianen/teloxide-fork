//! Telegram Bot API delivery backends for the generic drafter runtime.

use std::{collections::VecDeque, future::Future, num::NonZeroI32, time::Duration};

use teloxide_core::{
    errors::{ApiError, RequestError},
    payloads::{
        EditMessageTextSetters, SendMessageDraftSetters, SendMessageSetters,
        SendRichMessageDraftSetters, SendRichMessageSetters,
    },
    requests::{InvalidValueReason, RequestFieldPath, RequestValidationError, Requester},
    types::{
        BusinessConnectionId, CallbackQueryId, ChatId, EffectId, EphemeralMessageParameters,
        InlineKeyboardMarkup, InputRichMessage, LinkPreviewOptions, Message, MessageEntity,
        MessageId, ParseMode, ReplyMarkup, ReplyParameters, SuggestedPostParameters, ThreadId,
        TopicId, UserId, UserIdOutOfChatRange,
    },
    Bot,
};

use super::{
    preview_address_policy::{classify_preview_address, PreviewAddress},
    CleanupFailure, DeliveryCertainty, DraftConfig, DraftId, DraftSink, DraftStartError, Drafter,
    DrafterBackend, DrafterCapabilities, DrafterErrorClass, DrafterErrorDisposition, DrafterMode,
    DrafterOperation, DrafterRateLimitKey, DrafterRequestContext, DrafterRequestError,
    DrafterTerminalOutcome, InProcessRateLimiter, PreviewAck, PreviewOutcome, ReplacePreview,
};

fn classify_request_error(
    operation: DrafterOperation,
    error: &DrafterRequestError,
) -> DrafterErrorDisposition {
    let error = match error {
        DrafterRequestError::Inner(error) => error,
        DrafterRequestError::Acquire(_) => {
            return DrafterErrorDisposition {
                class: DrafterErrorClass::Permanent,
                delivery: DeliveryCertainty::NotAttempted,
            };
        }
        DrafterRequestError::Timeout => {
            return DrafterErrorDisposition {
                class: DrafterErrorClass::Ambiguous,
                delivery: DeliveryCertainty::Unknown,
            };
        }
    };
    let (class, delivery) = match error {
        RequestError::RetryAfter(seconds) => (
            DrafterErrorClass::RetryAfter {
                delay: Duration::from_secs(seconds.seconds() as u64),
                scope: super::DrafterRateLimitScope::Global,
            },
            DeliveryCertainty::Rejected,
        ),
        RequestError::Api(ApiError::ServerFailure(_))
        | RequestError::Network(_)
        | RequestError::Io(_)
        | RequestError::InvalidJson { .. } => (
            DrafterErrorClass::Transient {
                retry_safe: !matches!(
                    operation,
                    DrafterOperation::PreviewFirstSend
                        | DrafterOperation::SegmentCommit
                        | DrafterOperation::Final
                ),
            },
            DeliveryCertainty::Unknown,
        ),
        RequestError::Validation(_) | RequestError::Serialization(_) => {
            (DrafterErrorClass::InvalidPayload, DeliveryCertainty::NotAttempted)
        }
        RequestError::Api(_) | RequestError::MigrateToChatId(_) => {
            (DrafterErrorClass::Permanent, DeliveryCertainty::Rejected)
        }
    };
    DrafterErrorDisposition { class, delivery }
}

fn is_message_not_modified(error: &DrafterRequestError) -> bool {
    matches!(error, DrafterRequestError::Inner(RequestError::Api(ApiError::MessageNotModified)))
}

/// Options for permanent text and rich-message requests.
///
/// Status backends copy only the preview-safe subset into their temporary
/// status message. Final-only fields such as buttons, message effects, paid
/// broadcasts and suggested-post parameters are never applied to that
/// temporary request.
#[derive(Clone, Debug, Default)]
pub struct TelegramSendOptions {
    pub business_connection_id: Option<BusinessConnectionId>,
    pub message_thread_id: Option<ThreadId>,
    pub direct_messages_topic_id: Option<TopicId>,
    /// Parameters for sending an ephemeral message.
    pub ephemeral_message_parameters: Option<EphemeralMessageParameters>,
    /// Legacy receiver field; prefer `ephemeral_message_parameters`.
    pub receiver_user_id: Option<UserId>,
    /// Legacy callback field; prefer `ephemeral_message_parameters`.
    pub callback_query_id: Option<CallbackQueryId>,
    pub parse_mode: Option<ParseMode>,
    pub entities: Option<Vec<MessageEntity>>,
    pub link_preview_options: Option<LinkPreviewOptions>,
    pub disable_notification: Option<bool>,
    pub protect_content: Option<bool>,
    pub allow_paid_broadcast: Option<bool>,
    pub message_effect_id: Option<EffectId>,
    pub suggested_post_parameters: Option<SuggestedPostParameters>,
    pub reply_parameters: Option<ReplyParameters>,
    pub reply_markup: Option<ReplyMarkup>,
}

impl TelegramSendOptions {
    fn effective_ephemeral_parameters(&self) -> Option<EphemeralMessageParameters> {
        self.ephemeral_message_parameters.clone().or_else(|| {
            if let Some(receiver) = self.receiver_user_id {
                let mut value = EphemeralMessageParameters::new(receiver);
                if let Some(callback) = &self.callback_query_id {
                    value = value.callback_query_id(callback.0.clone());
                }
                Some(value)
            } else {
                self.callback_query_id
                    .as_ref()
                    .map(|callback| EphemeralMessageParameters::reply(callback.0.clone()))
            }
        })
    }

    // Ordinary edit/delete routing only has a chat and message ID.
    #[track_caller]
    fn assert_ordinary_preview(&self) {
        match classify_preview_address(
            self.business_connection_id.is_some(),
            self.ephemeral_message_parameters.is_some(),
            self.receiver_user_id.is_some(),
            self.callback_query_id.is_some(),
        ) {
            PreviewAddress::Ordinary => {}
            PreviewAddress::Business => {
                panic!("business_connection_id cannot be used with an ordinary drafter preview")
            }
            PreviewAddress::Ephemeral => {
                panic!("ephemeral send options cannot be used with an ordinary drafter preview")
            }
        }
    }

    fn preview_safe(&self) -> Self {
        let mut options = self.clone();
        // An ephemeral send is not a regular status message: the returned
        // identifier must be edited through editEphemeralMessage*, not
        // editMessageText. Status backends therefore must never inherit it.
        options.ephemeral_message_parameters = None;
        options.receiver_user_id = None;
        options.callback_query_id = None;
        options.allow_paid_broadcast = None;
        options.message_effect_id = None;
        options.suggested_post_parameters = None;
        options.reply_markup = None;
        options
    }

    #[must_use]
    pub fn message_thread_id(mut self, value: ThreadId) -> Self {
        self.message_thread_id = Some(value);
        self
    }

    #[must_use]
    pub fn reply_parameters(mut self, value: ReplyParameters) -> Self {
        self.reply_parameters = Some(value);
        self
    }

    #[must_use]
    pub fn business_connection_id(mut self, value: BusinessConnectionId) -> Self {
        self.business_connection_id = Some(value);
        self
    }

    #[must_use]
    pub fn direct_messages_topic_id(mut self, value: TopicId) -> Self {
        self.direct_messages_topic_id = Some(value);
        self
    }

    /// Compatibility builder for the pre-10.3 receiver field.
    ///
    /// The value is encoded into [`EphemeralMessageParameters`] when the
    /// request is built; explicit `ephemeral_message_parameters` wins.
    #[must_use]
    pub fn receiver_user_id(mut self, value: UserId) -> Self {
        self.receiver_user_id = Some(value);
        self
    }

    /// Compatibility builder for the pre-10.3 callback-query field.
    #[must_use]
    pub fn callback_query_id(mut self, value: CallbackQueryId) -> Self {
        self.callback_query_id = Some(value);
        self
    }

    #[must_use]
    pub fn ephemeral_message_parameters(mut self, value: EphemeralMessageParameters) -> Self {
        self.ephemeral_message_parameters = Some(value);
        self
    }

    #[must_use]
    pub fn parse_mode(mut self, value: ParseMode) -> Self {
        self.parse_mode = Some(value);
        self
    }

    #[must_use]
    pub fn entities(mut self, value: Vec<MessageEntity>) -> Self {
        self.entities = Some(value);
        self
    }

    #[must_use]
    pub fn link_preview_options(mut self, value: LinkPreviewOptions) -> Self {
        self.link_preview_options = Some(value);
        self
    }

    #[must_use]
    pub fn disable_notification(mut self, value: bool) -> Self {
        self.disable_notification = Some(value);
        self
    }

    #[must_use]
    pub fn protect_content(mut self, value: bool) -> Self {
        self.protect_content = Some(value);
        self
    }

    #[must_use]
    pub fn allow_paid_broadcast(mut self, value: bool) -> Self {
        self.allow_paid_broadcast = Some(value);
        self
    }

    #[must_use]
    pub fn message_effect_id(mut self, value: EffectId) -> Self {
        self.message_effect_id = Some(value);
        self
    }

    #[must_use]
    pub fn suggested_post_parameters(mut self, value: SuggestedPostParameters) -> Self {
        self.suggested_post_parameters = Some(value);
        self
    }

    #[must_use]
    pub fn reply_markup(mut self, value: ReplyMarkup) -> Self {
        self.reply_markup = Some(value);
        self
    }
}

/// Options accepted by the native draft methods.
#[derive(Clone, Debug, Default)]
pub struct TelegramDraftOptions {
    pub message_thread_id: Option<ThreadId>,
    pub parse_mode: Option<ParseMode>,
    pub entities: Option<Vec<MessageEntity>>,
    pub can_stop: Option<bool>,
    pub keep_on_stop: Option<bool>,
}

impl TelegramDraftOptions {
    #[must_use]
    pub fn message_thread_id(mut self, value: ThreadId) -> Self {
        self.message_thread_id = Some(value);
        self
    }

    #[must_use]
    pub fn parse_mode(mut self, value: ParseMode) -> Self {
        self.parse_mode = Some(value);
        self
    }

    #[must_use]
    pub fn entities(mut self, value: Vec<MessageEntity>) -> Self {
        self.entities = Some(value);
        self
    }

    #[must_use]
    pub fn can_stop(mut self, value: bool) -> Self {
        self.can_stop = Some(value);
        self
    }

    #[must_use]
    pub fn keep_on_stop(mut self, value: bool) -> Self {
        self.keep_on_stop = Some(value);
        self
    }

    /// Enables Telegram's native Stop button for streamed drafts.
    #[must_use]
    pub fn stop_button(self) -> Self {
        self.can_stop(true)
    }

    /// Keeps the partial draft when the user presses Telegram's Stop button.
    #[must_use]
    pub fn preserve_on_stop(self) -> Self {
        self.keep_on_stop(true)
    }
}

/// Options accepted by edit-message requests.
#[derive(Clone, Debug, Default)]
pub struct TelegramEditOptions {
    pub business_connection_id: Option<BusinessConnectionId>,
    pub parse_mode: Option<ParseMode>,
    pub entities: Option<Vec<MessageEntity>>,
    pub link_preview_options: Option<LinkPreviewOptions>,
    pub reply_markup: Option<InlineKeyboardMarkup>,
}

impl TelegramEditOptions {
    #[track_caller]
    fn assert_ordinary_preview(&self) {
        assert!(
            matches!(
                classify_preview_address(
                    self.business_connection_id.is_some(),
                    false,
                    false,
                    false
                ),
                PreviewAddress::Ordinary
            ),
            "business_connection_id cannot be used to edit an ordinary drafter preview"
        );
    }

    #[must_use]
    pub fn business_connection_id(mut self, value: BusinessConnectionId) -> Self {
        self.business_connection_id = Some(value);
        self
    }

    #[must_use]
    pub fn parse_mode(mut self, value: ParseMode) -> Self {
        self.parse_mode = Some(value);
        self
    }

    #[must_use]
    pub fn entities(mut self, value: Vec<MessageEntity>) -> Self {
        self.entities = Some(value);
        self
    }

    #[must_use]
    pub fn link_preview_options(mut self, value: LinkPreviewOptions) -> Self {
        self.link_preview_options = Some(value);
        self
    }

    #[must_use]
    pub fn reply_markup(mut self, value: InlineKeyboardMarkup) -> Self {
        self.reply_markup = Some(value);
        self
    }
}

fn apply_text_send_options<T>(mut request: T, options: &TelegramSendOptions) -> T
where
    T: SendMessageSetters,
{
    if let Some(value) = options.business_connection_id.clone() {
        request = request.business_connection_id(value);
    }
    if let Some(value) = options.message_thread_id {
        request = request.message_thread_id(value);
    }
    if let Some(value) = options.direct_messages_topic_id {
        request = request.direct_messages_topic_id(value);
    }
    if let Some(value) = options.effective_ephemeral_parameters() {
        request = request.ephemeral_message_parameters(value);
    }
    if let Some(value) = options.parse_mode {
        request = request.parse_mode(value);
    }
    if let Some(value) = options.entities.clone() {
        request = request.entities(value);
    }
    if let Some(value) = options.link_preview_options.clone() {
        request = request.link_preview_options(value);
    }
    if let Some(value) = options.disable_notification {
        request = request.disable_notification(value);
    }
    if let Some(value) = options.protect_content {
        request = request.protect_content(value);
    }
    if let Some(value) = options.allow_paid_broadcast {
        request = request.allow_paid_broadcast(value);
    }
    if let Some(value) = options.message_effect_id.clone() {
        request = request.message_effect_id(value);
    }
    if let Some(value) = options.suggested_post_parameters.clone() {
        request = request.suggested_post_parameters(value);
    }
    if let Some(value) = options.reply_parameters.clone() {
        request = request.reply_parameters(value);
    }
    if let Some(value) = options.reply_markup.clone() {
        request = request.reply_markup(value);
    }
    request
}

fn apply_rich_send_options<T>(mut request: T, options: &TelegramSendOptions) -> T
where
    T: SendRichMessageSetters,
{
    if let Some(value) = options.business_connection_id.clone() {
        request = request.business_connection_id(value);
    }
    if let Some(value) = options.message_thread_id {
        request = request.message_thread_id(value);
    }
    if let Some(value) = options.direct_messages_topic_id {
        request = request.direct_messages_topic_id(value);
    }
    if let Some(value) = options.effective_ephemeral_parameters() {
        request = request.ephemeral_message_parameters(value);
    }
    if let Some(value) = options.disable_notification {
        request = request.disable_notification(value);
    }
    if let Some(value) = options.protect_content {
        request = request.protect_content(value);
    }
    if let Some(value) = options.allow_paid_broadcast {
        request = request.allow_paid_broadcast(value);
    }
    if let Some(value) = options.message_effect_id.clone() {
        request = request.message_effect_id(value);
    }
    if let Some(value) = options.suggested_post_parameters.clone() {
        request = request.suggested_post_parameters(value);
    }
    if let Some(value) = options.reply_parameters.clone() {
        request = request.reply_parameters(value);
    }
    if let Some(value) = options.reply_markup.clone() {
        request = request.reply_markup(value);
    }
    request
}

fn apply_draft_options<T>(mut request: T, options: &TelegramDraftOptions) -> T
where
    T: SendMessageDraftSetters,
{
    if let Some(value) = options.message_thread_id {
        request = request.message_thread_id(value);
    }
    if let Some(value) = options.parse_mode {
        request = request.parse_mode(value);
    }
    if let Some(value) = options.entities.clone() {
        request = request.entities(value);
    }
    if let Some(value) = options.can_stop {
        request = request.can_stop(value);
    }
    if let Some(value) = options.keep_on_stop {
        request = request.keep_on_stop(value);
    }
    request
}

fn apply_rich_draft_options<T>(mut request: T, options: &TelegramDraftOptions) -> T
where
    T: SendRichMessageDraftSetters,
{
    if let Some(value) = options.message_thread_id {
        request = request.message_thread_id(value);
    }
    if let Some(value) = options.can_stop {
        request = request.can_stop(value);
    }
    if let Some(value) = options.keep_on_stop {
        request = request.keep_on_stop(value);
    }
    request
}

fn apply_edit_options<T>(mut request: T, options: &TelegramEditOptions) -> T
where
    T: EditMessageTextSetters,
{
    if let Some(value) = options.business_connection_id.clone() {
        request = request.business_connection_id(value);
    }
    if let Some(value) = options.parse_mode {
        request = request.parse_mode(value);
    }
    if let Some(value) = options.entities.clone() {
        request = request.entities(value);
    }
    if let Some(value) = options.link_preview_options.clone() {
        request = request.link_preview_options(value);
    }
    if let Some(value) = options.reply_markup.clone() {
        request = request.reply_markup(value);
    }
    request
}

async fn cancel_unused_context(context: Option<DrafterRequestContext>) {
    if let Some(context) = context {
        context.cancel_unused().await;
    }
}

async fn execute_request<T, F, Fut>(
    context: &mut Option<DrafterRequestContext>,
    request_class: super::DrafterRequestClass,
    request: F,
) -> Result<T, DrafterRequestError>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<T, RequestError>>,
{
    match context.as_mut() {
        Some(context) => context.execute(request_class, request).await,
        None => request().await.map_err(DrafterRequestError::Inner),
    }
}

async fn send_text<R>(
    bot: &R,
    chat_id: ChatId,
    text: String,
    options: &TelegramSendOptions,
    context: &mut Option<DrafterRequestContext>,
) -> Result<Message, DrafterRequestError>
where
    R: Requester<Err = RequestError>,
    R::SendMessage: Send,
{
    execute_request(context, super::DrafterRequestClass::Send, || async {
        apply_text_send_options(bot.send_message(text).chat_id(chat_id), options).await
    })
    .await
}

async fn send_rich<R>(
    bot: &R,
    chat_id: ChatId,
    rich_message: InputRichMessage,
    options: &TelegramSendOptions,
    context: &mut Option<DrafterRequestContext>,
) -> Result<Message, DrafterRequestError>
where
    R: Requester<Err = RequestError>,
    R::SendRichMessage: Send,
{
    execute_request(context, super::DrafterRequestClass::Send, || async {
        apply_rich_send_options(bot.send_rich_message(rich_message).chat_id(chat_id), options).await
    })
    .await
}

async fn send_message_draft<R>(
    bot: &R,
    chat_id: UserId,
    draft_id: DraftId,
    preview: String,
    options: &TelegramDraftOptions,
    context: &mut Option<DrafterRequestContext>,
) -> Result<teloxide_core::types::True, DrafterRequestError>
where
    R: Requester<Err = RequestError>,
    R::SendMessageDraft: Send,
{
    execute_request(context, super::DrafterRequestClass::Send, || async {
        apply_draft_options(bot.send_message_draft(chat_id, draft_id.get()).text(preview), options)
            .await
    })
    .await
}

async fn send_rich_message_draft<R>(
    bot: &R,
    chat_id: UserId,
    draft_id: DraftId,
    preview: InputRichMessage,
    options: &TelegramDraftOptions,
    context: &mut Option<DrafterRequestContext>,
) -> Result<teloxide_core::types::True, DrafterRequestError>
where
    R: Requester<Err = RequestError>,
    R::SendRichMessageDraft: Send,
{
    execute_request(context, super::DrafterRequestClass::Send, || async {
        apply_rich_draft_options(
            bot.send_rich_message_draft(chat_id, draft_id.get(), preview),
            options,
        )
        .await
    })
    .await
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum PreviewTarget {
    #[default]
    NotSent,
    AcceptedWithoutId,
    Addressable(NonZeroI32),
}

impl PreviewTarget {
    fn from_accepted_id(id: MessageId) -> Self {
        match NonZeroI32::new(id.0) {
            Some(id) => Self::Addressable(id),
            None => Self::AcceptedWithoutId,
        }
    }

    fn addressable(self) -> Option<NonZeroI32> {
        match self {
            Self::Addressable(id) => Some(id),
            Self::NotSent | Self::AcceptedWithoutId => None,
        }
    }

    fn outcome(self) -> PreviewOutcome {
        match self {
            Self::AcceptedWithoutId => PreviewOutcome::AcceptedWithoutId,
            Self::NotSent | Self::Addressable(_) => PreviewOutcome::Acknowledged,
        }
    }

    async fn blocks_request(self, context: &mut Option<DrafterRequestContext>) -> bool {
        if self == Self::AcceptedWithoutId {
            cancel_unused_context(context.take()).await;
            true
        } else {
            false
        }
    }
}

fn no_addressable_preview() -> DrafterRequestError {
    DrafterRequestError::Inner(RequestError::Validation(RequestValidationError::InvalidValue {
        path: RequestFieldPath::field("message_id"),
        reason: InvalidValueReason::MustBeNonZero,
    }))
}

fn legacy_terminal<T>(outcome: DrafterTerminalOutcome<T>) -> Result<T, DrafterRequestError> {
    match outcome {
        DrafterTerminalOutcome::Acknowledged(output) => Ok(output),
        DrafterTerminalOutcome::AcceptedWithoutId => Err(no_addressable_preview()),
    }
}

async fn edit_text<R>(
    bot: &R,
    chat_id: ChatId,
    message_id: NonZeroI32,
    text: String,
    options: &TelegramEditOptions,
    context: &mut Option<DrafterRequestContext>,
) -> Result<Message, DrafterRequestError>
where
    R: Requester<Err = RequestError>,
    R::EditMessageText: Send,
{
    execute_request(context, super::DrafterRequestClass::Mutation, || async {
        apply_edit_options(
            bot.edit_message_text(chat_id, MessageId(message_id.get()), text),
            options,
        )
        .await
    })
    .await
}

async fn update_status_preview<R>(
    bot: &R,
    chat_id: ChatId,
    preview_target: &mut PreviewTarget,
    preview: String,
    preview_send_options: &TelegramSendOptions,
    edit_options: &TelegramEditOptions,
    context: &mut Option<DrafterRequestContext>,
) -> Result<PreviewOutcome, DrafterRequestError>
where
    R: Requester<Err = RequestError>,
    R::SendMessage: Send,
    R::EditMessageText: Send,
{
    if preview_target.blocks_request(context).await {
        return Ok(PreviewOutcome::AcceptedWithoutId);
    }
    let result = if let Some(message_id) = preview_target.addressable() {
        edit_text(bot, chat_id, message_id, preview, edit_options, context).await
    } else {
        let message = send_text(bot, chat_id, preview, preview_send_options, context).await?;
        *preview_target = PreviewTarget::from_accepted_id(message.id);
        Ok(message)
    };
    match result {
        Ok(_) => Ok(preview_target.outcome()),
        Err(error) if is_message_not_modified(&error) => Ok(preview_target.outcome()),
        Err(error) => Err(error),
    }
}

async fn delete_message<R>(
    bot: &R,
    chat_id: ChatId,
    message_id: NonZeroI32,
    context: &mut Option<DrafterRequestContext>,
) -> Result<(), DrafterRequestError>
where
    R: Requester<Err = RequestError>,
    R::DeleteMessage: Send,
{
    execute_request(context, super::DrafterRequestClass::Mutation, || async {
        bot.delete_message(chat_id, MessageId(message_id.get())).await.map(|_| ())
    })
    .await
}

async fn edit_rich_text(
    bot: &Bot,
    chat_id: ChatId,
    message_id: NonZeroI32,
    text: InputRichMessage,
    options: &TelegramEditOptions,
    context: &mut Option<DrafterRequestContext>,
) -> Result<Message, DrafterRequestError> {
    execute_request(context, super::DrafterRequestClass::Mutation, || async {
        apply_edit_options(
            bot.edit_message_rich_text(chat_id, MessageId(message_id.get()), text),
            options,
        )
        .await
    })
    .await
}

/// Native plain-text draft backend. Its target is a `UserId`, which prevents
/// accidentally issuing a native draft request for a group at construction.
pub struct NativeTextBackend<R> {
    bot: R,
    chat_id: UserId,
    final_chat_id: ChatId,
    draft_id: DraftId,
    send_options: TelegramSendOptions,
    draft_options: TelegramDraftOptions,
    request_context: Option<DrafterRequestContext>,
}

impl<R> NativeTextBackend<R> {
    /// Fails before creating a draft if its target cannot also receive
    /// the final message through the signed chat-ID interface.
    ///
    /// ```compile_fail,E0308
    /// use telorite::{drafter::NativeTextBackend, types::UserId};
    /// let _: NativeTextBackend<()> = NativeTextBackend::new((), UserId(42));
    /// ```
    ///
    /// ```
    /// use telorite::{
    ///     drafter::NativeTextBackend,
    ///     types::{UserId, UserIdOutOfChatRange},
    /// };
    /// # fn main() -> Result<(), UserIdOutOfChatRange> {
    /// let _: NativeTextBackend<()> = NativeTextBackend::new((), UserId(42))?;
    /// # Ok(()) }
    /// ```
    pub fn new(bot: R, chat_id: UserId) -> Result<Self, UserIdOutOfChatRange> {
        let final_chat_id = ChatId::try_from(chat_id)?;
        Ok(Self {
            bot,
            chat_id,
            final_chat_id,
            draft_id: DraftId::next(),
            send_options: TelegramSendOptions::default(),
            draft_options: TelegramDraftOptions::default(),
            request_context: None,
        })
    }

    #[must_use]
    pub fn with_draft_id(mut self, draft_id: DraftId) -> Self {
        self.draft_id = draft_id;
        self
    }

    #[must_use]
    pub fn message_thread_id(mut self, thread_id: ThreadId) -> Self {
        self.send_options.message_thread_id = Some(thread_id);
        self.draft_options.message_thread_id = Some(thread_id);
        self
    }

    #[must_use]
    pub fn reply_parameters(mut self, reply_parameters: ReplyParameters) -> Self {
        self.send_options.reply_parameters = Some(reply_parameters);
        self
    }

    /// Sets options for the final message only. The native draft has
    /// separate options and carries no business connection ID.
    #[must_use]
    pub fn send_options(mut self, options: TelegramSendOptions) -> Self {
        self.send_options = options;
        self
    }

    #[must_use]
    pub fn draft_options(mut self, options: TelegramDraftOptions) -> Self {
        self.draft_options = options;
        self
    }
}

impl<R> DrafterBackend for NativeTextBackend<R>
where
    R: Requester<Err = RequestError> + Clone + Send + Sync + 'static,
    R::SendMessageDraft: Send,
    R::SendMessage: Send,
{
    type Preview = String;
    type Final = String;
    type SegmentOutput = Message;
    type Output = Message;
    type Error = DrafterRequestError;

    fn capabilities(&self) -> DrafterCapabilities {
        DrafterCapabilities {
            mode: DrafterMode::NativeDraft,
            expires_without_refresh: true,
            supports_draft_thinking: true,
            supports_rich_preview: false,
        }
    }

    fn rate_limit_key(&self) -> DrafterRateLimitKey {
        DrafterRateLimitKey { chat_id: self.final_chat_id }
    }

    fn draft_id(&self) -> Option<DraftId> {
        Some(self.draft_id)
    }

    async fn update(&mut self, preview: String) -> Result<PreviewAck, DrafterRequestError> {
        let mut context = self.request_context.take();
        send_message_draft(
            &self.bot,
            self.chat_id,
            self.draft_id,
            preview,
            &self.draft_options,
            &mut context,
        )
        .await
        .map(|_| PreviewAck)
    }

    async fn commit_segment(
        &mut self,
        final_payload: &String,
    ) -> Result<Message, DrafterRequestError> {
        let mut context = self.request_context.take();
        let result = send_text(
            &self.bot,
            self.final_chat_id,
            final_payload.clone(),
            &self.send_options,
            &mut context,
        )
        .await;
        if result.is_ok() {
            self.draft_id = DraftId::next();
        }
        result
    }

    async fn finish(&mut self, final_payload: &String) -> Result<Message, DrafterRequestError> {
        let mut context = self.request_context.take();
        send_text(
            &self.bot,
            self.final_chat_id,
            final_payload.clone(),
            &self.send_options,
            &mut context,
        )
        .await
    }

    async fn abort(&mut self) -> Result<(), DrafterRequestError> {
        cancel_unused_context(self.request_context.take()).await;
        Ok(())
    }

    fn is_request_timeout(&self, error: &Self::Error) -> bool {
        matches!(error, DrafterRequestError::Timeout)
    }

    fn supports_request_scheduler(&self) -> bool {
        true
    }

    fn set_request_context(&mut self, context: Option<DrafterRequestContext>) {
        self.request_context = context;
    }

    fn classify_error(
        &self,
        operation: DrafterOperation,
        error: &DrafterRequestError,
    ) -> DrafterErrorDisposition {
        classify_request_error(operation, error)
    }
}

/// Native rich-message draft backend.
pub struct NativeRichBackend<R> {
    bot: R,
    chat_id: UserId,
    final_chat_id: ChatId,
    draft_id: DraftId,
    send_options: TelegramSendOptions,
    draft_options: TelegramDraftOptions,
    request_context: Option<DrafterRequestContext>,
}

impl<R> NativeRichBackend<R> {
    /// Fails before creating a draft if its target cannot also receive
    /// the final message through the signed chat-ID interface.
    pub fn new(bot: R, chat_id: UserId) -> Result<Self, UserIdOutOfChatRange> {
        let final_chat_id = ChatId::try_from(chat_id)?;
        Ok(Self {
            bot,
            chat_id,
            final_chat_id,
            draft_id: DraftId::next(),
            send_options: TelegramSendOptions::default(),
            draft_options: TelegramDraftOptions::default(),
            request_context: None,
        })
    }

    #[must_use]
    pub fn with_draft_id(mut self, draft_id: DraftId) -> Self {
        self.draft_id = draft_id;
        self
    }

    #[must_use]
    pub fn message_thread_id(mut self, thread_id: ThreadId) -> Self {
        self.send_options.message_thread_id = Some(thread_id);
        self.draft_options.message_thread_id = Some(thread_id);
        self
    }

    #[must_use]
    pub fn reply_parameters(mut self, reply_parameters: ReplyParameters) -> Self {
        self.send_options.reply_parameters = Some(reply_parameters);
        self
    }

    /// Sets options for the final message only. The native draft has
    /// separate options and carries no business connection ID.
    #[must_use]
    pub fn send_options(mut self, options: TelegramSendOptions) -> Self {
        self.send_options = options;
        self
    }

    #[must_use]
    pub fn draft_options(mut self, options: TelegramDraftOptions) -> Self {
        self.draft_options = options;
        self
    }
}

impl<R> DrafterBackend for NativeRichBackend<R>
where
    R: Requester<Err = RequestError> + Clone + Send + Sync + 'static,
    R::SendRichMessageDraft: Send,
    R::SendRichMessage: Send,
{
    type Preview = InputRichMessage;
    type Final = InputRichMessage;
    type SegmentOutput = Message;
    type Output = Message;
    type Error = DrafterRequestError;

    fn capabilities(&self) -> DrafterCapabilities {
        DrafterCapabilities {
            mode: DrafterMode::NativeDraft,
            expires_without_refresh: true,
            supports_draft_thinking: true,
            supports_rich_preview: true,
        }
    }

    fn rate_limit_key(&self) -> DrafterRateLimitKey {
        DrafterRateLimitKey { chat_id: self.final_chat_id }
    }

    fn draft_id(&self) -> Option<DraftId> {
        Some(self.draft_id)
    }

    async fn update(
        &mut self,
        preview: InputRichMessage,
    ) -> Result<PreviewAck, DrafterRequestError> {
        let mut context = self.request_context.take();
        send_rich_message_draft(
            &self.bot,
            self.chat_id,
            self.draft_id,
            preview,
            &self.draft_options,
            &mut context,
        )
        .await
        .map(|_| PreviewAck)
    }

    async fn commit_segment(
        &mut self,
        final_payload: &InputRichMessage,
    ) -> Result<Message, DrafterRequestError> {
        let mut context = self.request_context.take();
        let result = send_rich(
            &self.bot,
            self.final_chat_id,
            final_payload.clone(),
            &self.send_options,
            &mut context,
        )
        .await;
        if result.is_ok() {
            self.draft_id = DraftId::next();
        }
        result
    }

    async fn finish(
        &mut self,
        final_payload: &InputRichMessage,
    ) -> Result<Message, DrafterRequestError> {
        let mut context = self.request_context.take();
        send_rich(
            &self.bot,
            self.final_chat_id,
            final_payload.clone(),
            &self.send_options,
            &mut context,
        )
        .await
    }

    async fn abort(&mut self) -> Result<(), DrafterRequestError> {
        cancel_unused_context(self.request_context.take()).await;
        Ok(())
    }

    fn is_request_timeout(&self, error: &Self::Error) -> bool {
        matches!(error, DrafterRequestError::Timeout)
    }

    fn supports_request_scheduler(&self) -> bool {
        true
    }

    fn set_request_context(&mut self, context: Option<DrafterRequestContext>) {
        self.request_context = context;
    }

    fn classify_error(
        &self,
        operation: DrafterOperation,
        error: &DrafterRequestError,
    ) -> DrafterErrorDisposition {
        classify_request_error(operation, error)
    }
}

/// Plain status preview followed by a separate rich permanent message.
pub struct StatusThenRichBackend<R> {
    bot: R,
    chat_id: ChatId,
    preview_send_options: TelegramSendOptions,
    final_send_options: TelegramSendOptions,
    edit_options: TelegramEditOptions,
    cleanup: StatusPreviewCleanup,
    request_context: Option<DrafterRequestContext>,
}

/// Whether the status message is removed after final delivery.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StatusCleanup {
    Keep,
    DeleteAfterFinalSuccess,
}

/// Shared status-preview cleanup state and lifecycle for the
/// status-then-final backends (text and rich) (#354).
///
/// One implementation of the cleanup policy: eligibility, moving the
/// preview into the pending queue, best-effort post-delivery cleanup
/// (failures recorded, loop continues) and abort cleanup (first error
/// stops and propagates, entry retained). Payload-specific send/edit
/// logic stays in the individual backends.
struct StatusPreviewCleanup {
    preview_target: PreviewTarget,
    policy: StatusCleanup,
    failure: Option<CleanupFailure<DrafterRequestError>>,
    pending_ids: VecDeque<NonZeroI32>,
}

impl StatusPreviewCleanup {
    fn new() -> Self {
        Self {
            preview_target: PreviewTarget::NotSent,
            policy: StatusCleanup::DeleteAfterFinalSuccess,
            failure: None,
            pending_ids: VecDeque::new(),
        }
    }

    fn set_policy(&mut self, policy: StatusCleanup) {
        self.policy = policy;
    }

    fn preview_message_id(&self) -> Option<MessageId> {
        self.preview_target.addressable().map(|id| MessageId(id.get()))
    }

    /// Whether a cleanup request is currently possible (shared by the
    /// after-delivery and abort possible-probes).
    fn cleanup_possible(&self) -> bool {
        self.preview_target != PreviewTarget::AcceptedWithoutId
            && self.policy == StatusCleanup::DeleteAfterFinalSuccess
            && (self.preview_target.addressable().is_some() || !self.pending_ids.is_empty())
    }

    fn queue_preview_for_cleanup(&mut self) {
        if let Some(message_id) = self.preview_target.addressable() {
            self.preview_target = PreviewTarget::NotSent;
            self.pending_ids.push_back(message_id);
        }
    }

    /// Detaches the current preview into the pending queue; returns
    /// whether any cleanup work is pending.
    fn prepare_after_delivery(&mut self) -> bool {
        if self.preview_target == PreviewTarget::AcceptedWithoutId
            || self.policy != StatusCleanup::DeleteAfterFinalSuccess
        {
            return false;
        }
        self.queue_preview_for_cleanup();
        !self.pending_ids.is_empty()
    }

    fn take_failure(&mut self) -> Option<CleanupFailure<DrafterRequestError>> {
        self.failure.take()
    }

    /// Best-effort cleanup after successful delivery: every pending
    /// deletion is attempted, failures are recorded (last one wins via
    /// `take_failure`) and the loop continues.
    async fn run_after_delivery<R>(
        &mut self,
        bot: &R,
        chat_id: ChatId,
        context: &mut Option<DrafterRequestContext>,
    ) -> Result<(), DrafterRequestError>
    where
        R: Requester<Err = RequestError>,
        R::DeleteMessage: Send,
    {
        if self.preview_target.blocks_request(context).await {
            return Ok(());
        }
        if self.policy != StatusCleanup::DeleteAfterFinalSuccess {
            cancel_unused_context(context.take()).await;
            return Ok(());
        }
        while let Some(message_id) = self.pending_ids.front().copied() {
            let result = delete_message(bot, chat_id, message_id, context).await;
            self.pending_ids.pop_front();
            if let Err(error) = result {
                self.failure =
                    Some(CleanupFailure { message_id: MessageId(message_id.get()), error });
            }
        }
        Ok(())
    }

    /// Abort cleanup: deletions stop at the first error, which
    /// propagates with its pending entry retained for a retry.
    async fn run_abort<R>(
        &mut self,
        bot: &R,
        chat_id: ChatId,
        context: &mut Option<DrafterRequestContext>,
    ) -> Result<(), DrafterRequestError>
    where
        R: Requester<Err = RequestError>,
        R::DeleteMessage: Send,
    {
        if self.preview_target.blocks_request(context).await {
            return Ok(());
        }
        if self.policy != StatusCleanup::DeleteAfterFinalSuccess {
            cancel_unused_context(context.take()).await;
            return Ok(());
        }
        self.queue_preview_for_cleanup();
        if self.pending_ids.is_empty() {
            cancel_unused_context(context.take()).await;
            return Ok(());
        }
        while let Some(message_id) = self.pending_ids.front().copied() {
            delete_message(bot, chat_id, message_id, context).await?;
            self.pending_ids.pop_front();
        }
        Ok(())
    }
}

impl<R> StatusThenRichBackend<R> {
    #[must_use]
    pub fn new(bot: R, chat_id: ChatId) -> Self {
        Self {
            bot,
            chat_id,
            preview_send_options: TelegramSendOptions::default(),
            final_send_options: TelegramSendOptions::default(),
            edit_options: TelegramEditOptions::default(),
            cleanup: StatusPreviewCleanup::new(),
            request_context: None,
        }
    }

    #[must_use]
    pub fn reply_parameters(mut self, reply_parameters: ReplyParameters) -> Self {
        self.preview_send_options.reply_parameters = Some(reply_parameters.clone());
        self.final_send_options.reply_parameters = Some(reply_parameters);
        self
    }

    #[must_use]
    pub fn message_thread_id(mut self, thread_id: ThreadId) -> Self {
        self.preview_send_options.message_thread_id = Some(thread_id);
        self.final_send_options.message_thread_id = Some(thread_id);
        self
    }

    /// Sets options for the final rich message and derives ordinary preview
    /// options.
    ///
    /// # Panics
    ///
    /// Panics if the options specify a business connection or ephemeral
    /// addressing (including legacy fields). Use [Self::final_send_options]
    /// to apply these only to the final message, with an ordinary preview.
    #[track_caller]
    #[must_use]
    pub fn send_options(mut self, options: TelegramSendOptions) -> Self {
        options.assert_ordinary_preview();
        self.preview_send_options = options.preview_safe();
        self.final_send_options = options;
        self
    }

    /// Sets options for the temporary status message only.
    ///
    /// # Panics
    ///
    /// Panics if the options specify a business connection or ephemeral
    /// addressing (including legacy fields). Use [Self::final_send_options]
    /// to apply these only to the final message, with an ordinary preview.
    #[track_caller]
    #[must_use]
    pub fn preview_send_options(mut self, options: TelegramSendOptions) -> Self {
        options.assert_ordinary_preview();
        self.preview_send_options = options.preview_safe();
        self
    }

    /// Sets options for the permanent rich message only.
    #[must_use]
    pub fn final_send_options(mut self, options: TelegramSendOptions) -> Self {
        self.final_send_options = options;
        self
    }

    /// Sets options for editing the ordinary preview.
    ///
    /// # Panics
    ///
    /// Panics if the options specify a business connection. The preview
    /// is identified by its ordinary chat and message IDs.
    #[track_caller]
    #[must_use]
    pub fn edit_options(mut self, options: TelegramEditOptions) -> Self {
        options.assert_ordinary_preview();
        self.edit_options = options;
        self
    }

    #[must_use]
    pub fn cleanup(mut self, cleanup: StatusCleanup) -> Self {
        self.cleanup.set_policy(cleanup);
        self
    }
}

impl<R> DrafterBackend for StatusThenRichBackend<R>
where
    R: Requester<Err = RequestError> + Clone + Send + Sync + 'static,
    R::SendMessage: Send,
    R::EditMessageText: Send,
    R::SendRichMessage: Send,
    R::DeleteMessage: Send,
{
    type Preview = String;
    type Final = InputRichMessage;
    type SegmentOutput = Message;
    type Output = Message;
    type Error = DrafterRequestError;

    fn capabilities(&self) -> DrafterCapabilities {
        DrafterCapabilities {
            mode: DrafterMode::StatusEditThenSendFinal,
            expires_without_refresh: false,
            supports_draft_thinking: false,
            supports_rich_preview: false,
        }
    }

    fn rate_limit_key(&self) -> DrafterRateLimitKey {
        DrafterRateLimitKey { chat_id: self.chat_id }
    }

    fn preview_message_id(&self) -> Option<MessageId> {
        self.cleanup.preview_message_id()
    }

    async fn update(&mut self, preview: String) -> Result<PreviewAck, DrafterRequestError> {
        let already_accepted = self.cleanup.preview_target == PreviewTarget::AcceptedWithoutId;
        self.update_outcome(preview).await?;
        if already_accepted {
            Err(no_addressable_preview())
        } else {
            Ok(PreviewAck)
        }
    }

    async fn update_outcome(
        &mut self,
        preview: String,
    ) -> Result<PreviewOutcome, DrafterRequestError> {
        let mut context = self.request_context.take();
        update_status_preview(
            &self.bot,
            self.chat_id,
            &mut self.cleanup.preview_target,
            preview,
            &self.preview_send_options,
            &self.edit_options,
            &mut context,
        )
        .await
    }

    async fn commit_segment(
        &mut self,
        final_payload: &InputRichMessage,
    ) -> Result<Message, DrafterRequestError> {
        legacy_terminal(self.commit_segment_outcome(final_payload).await?)
    }

    async fn commit_segment_outcome(
        &mut self,
        final_payload: &InputRichMessage,
    ) -> Result<DrafterTerminalOutcome<Message>, DrafterRequestError> {
        self.finish_outcome(final_payload).await
    }

    async fn finish(
        &mut self,
        final_payload: &InputRichMessage,
    ) -> Result<Message, DrafterRequestError> {
        legacy_terminal(self.finish_outcome(final_payload).await?)
    }

    async fn finish_outcome(
        &mut self,
        final_payload: &InputRichMessage,
    ) -> Result<DrafterTerminalOutcome<Message>, DrafterRequestError> {
        let mut context = self.request_context.take();
        if self.cleanup.preview_target.blocks_request(&mut context).await {
            return Ok(DrafterTerminalOutcome::AcceptedWithoutId);
        }
        send_rich(
            &self.bot,
            self.chat_id,
            final_payload.clone(),
            &self.final_send_options,
            &mut context,
        )
        .await
        .map(DrafterTerminalOutcome::Acknowledged)
    }

    async fn cleanup_after_delivery(&mut self) -> Result<(), DrafterRequestError> {
        let mut context = self.request_context.take();
        self.cleanup.run_after_delivery(&self.bot, self.chat_id, &mut context).await
    }

    fn cleanup_after_delivery_possible(&self) -> bool {
        self.cleanup.cleanup_possible()
    }

    fn prepare_cleanup_after_delivery(&mut self) -> bool {
        self.cleanup.prepare_after_delivery()
    }

    async fn abort(&mut self) -> Result<(), DrafterRequestError> {
        let mut context = self.request_context.take();
        self.cleanup.run_abort(&self.bot, self.chat_id, &mut context).await
    }

    fn abort_request_possible(&self) -> bool {
        self.cleanup.cleanup_possible()
    }

    fn is_request_timeout(&self, error: &Self::Error) -> bool {
        matches!(error, DrafterRequestError::Timeout)
    }

    fn supports_request_scheduler(&self) -> bool {
        true
    }

    fn set_request_context(&mut self, context: Option<DrafterRequestContext>) {
        self.request_context = context;
    }

    fn classify_error(
        &self,
        operation: DrafterOperation,
        error: &DrafterRequestError,
    ) -> DrafterErrorDisposition {
        let operation = if self.cleanup.preview_message_id().is_none()
            && matches!(operation, DrafterOperation::Preview)
        {
            DrafterOperation::PreviewFirstSend
        } else {
            operation
        };
        classify_request_error(operation, error)
    }

    fn take_cleanup_failure(&mut self) -> Option<CleanupFailure<Self::Error>> {
        self.cleanup.take_failure()
    }
}

/// Plain status preview followed by a separate plain permanent message.
pub struct StatusThenTextBackend<R> {
    bot: R,
    chat_id: ChatId,
    preview_send_options: TelegramSendOptions,
    final_send_options: TelegramSendOptions,
    edit_options: TelegramEditOptions,
    cleanup: StatusPreviewCleanup,
    request_context: Option<DrafterRequestContext>,
}

impl<R> StatusThenTextBackend<R> {
    #[must_use]
    pub fn new(bot: R, chat_id: ChatId) -> Self {
        Self {
            bot,
            chat_id,
            preview_send_options: TelegramSendOptions::default(),
            final_send_options: TelegramSendOptions::default(),
            edit_options: TelegramEditOptions::default(),
            cleanup: StatusPreviewCleanup::new(),
            request_context: None,
        }
    }

    #[must_use]
    pub fn reply_parameters(mut self, reply_parameters: ReplyParameters) -> Self {
        self.preview_send_options.reply_parameters = Some(reply_parameters.clone());
        self.final_send_options.reply_parameters = Some(reply_parameters);
        self
    }

    #[must_use]
    pub fn message_thread_id(mut self, thread_id: ThreadId) -> Self {
        self.preview_send_options.message_thread_id = Some(thread_id);
        self.final_send_options.message_thread_id = Some(thread_id);
        self
    }

    /// Sets options for the final text message and derives ordinary preview
    /// options.
    ///
    /// # Panics
    ///
    /// Panics if the options specify a business connection or ephemeral
    /// addressing (including legacy fields). Use [Self::final_send_options]
    /// to apply these only to the final message, with an ordinary preview.
    #[track_caller]
    #[must_use]
    pub fn send_options(mut self, options: TelegramSendOptions) -> Self {
        options.assert_ordinary_preview();
        self.preview_send_options = options.preview_safe();
        self.final_send_options = options;
        self
    }

    /// Sets options for the temporary status message only.
    ///
    /// # Panics
    ///
    /// Panics if the options specify a business connection or ephemeral
    /// addressing (including legacy fields). Use [Self::final_send_options]
    /// to apply these only to the final message, with an ordinary preview.
    #[track_caller]
    #[must_use]
    pub fn preview_send_options(mut self, options: TelegramSendOptions) -> Self {
        options.assert_ordinary_preview();
        self.preview_send_options = options.preview_safe();
        self
    }

    /// Sets options for the permanent text message only.
    #[must_use]
    pub fn final_send_options(mut self, options: TelegramSendOptions) -> Self {
        self.final_send_options = options;
        self
    }

    /// Sets options for editing the ordinary preview.
    ///
    /// # Panics
    ///
    /// Panics if the options specify a business connection. The preview
    /// is identified by its ordinary chat and message IDs.
    #[track_caller]
    #[must_use]
    pub fn edit_options(mut self, options: TelegramEditOptions) -> Self {
        options.assert_ordinary_preview();
        self.edit_options = options;
        self
    }

    #[must_use]
    pub fn cleanup(mut self, cleanup: StatusCleanup) -> Self {
        self.cleanup.set_policy(cleanup);
        self
    }
}

impl<R> DrafterBackend for StatusThenTextBackend<R>
where
    R: Requester<Err = RequestError> + Clone + Send + Sync + 'static,
    R::SendMessage: Send,
    R::EditMessageText: Send,
    R::DeleteMessage: Send,
{
    type Preview = String;
    type Final = String;
    type SegmentOutput = Message;
    type Output = Message;
    type Error = DrafterRequestError;

    fn capabilities(&self) -> DrafterCapabilities {
        DrafterCapabilities {
            mode: DrafterMode::StatusEditThenSendFinal,
            expires_without_refresh: false,
            supports_draft_thinking: false,
            supports_rich_preview: false,
        }
    }

    fn rate_limit_key(&self) -> DrafterRateLimitKey {
        DrafterRateLimitKey { chat_id: self.chat_id }
    }

    fn preview_message_id(&self) -> Option<MessageId> {
        self.cleanup.preview_message_id()
    }

    async fn update(&mut self, preview: String) -> Result<PreviewAck, DrafterRequestError> {
        let already_accepted = self.cleanup.preview_target == PreviewTarget::AcceptedWithoutId;
        self.update_outcome(preview).await?;
        if already_accepted {
            Err(no_addressable_preview())
        } else {
            Ok(PreviewAck)
        }
    }

    async fn update_outcome(
        &mut self,
        preview: String,
    ) -> Result<PreviewOutcome, DrafterRequestError> {
        let mut context = self.request_context.take();
        update_status_preview(
            &self.bot,
            self.chat_id,
            &mut self.cleanup.preview_target,
            preview,
            &self.preview_send_options,
            &self.edit_options,
            &mut context,
        )
        .await
    }

    async fn commit_segment(
        &mut self,
        final_payload: &String,
    ) -> Result<Message, DrafterRequestError> {
        legacy_terminal(self.commit_segment_outcome(final_payload).await?)
    }

    async fn commit_segment_outcome(
        &mut self,
        final_payload: &String,
    ) -> Result<DrafterTerminalOutcome<Message>, DrafterRequestError> {
        self.finish_outcome(final_payload).await
    }

    async fn finish(&mut self, final_payload: &String) -> Result<Message, DrafterRequestError> {
        legacy_terminal(self.finish_outcome(final_payload).await?)
    }

    async fn finish_outcome(
        &mut self,
        final_payload: &String,
    ) -> Result<DrafterTerminalOutcome<Message>, DrafterRequestError> {
        let mut context = self.request_context.take();
        if self.cleanup.preview_target.blocks_request(&mut context).await {
            return Ok(DrafterTerminalOutcome::AcceptedWithoutId);
        }
        send_text(
            &self.bot,
            self.chat_id,
            final_payload.clone(),
            &self.final_send_options,
            &mut context,
        )
        .await
        .map(DrafterTerminalOutcome::Acknowledged)
    }

    async fn cleanup_after_delivery(&mut self) -> Result<(), DrafterRequestError> {
        let mut context = self.request_context.take();
        self.cleanup.run_after_delivery(&self.bot, self.chat_id, &mut context).await
    }

    fn cleanup_after_delivery_possible(&self) -> bool {
        self.cleanup.cleanup_possible()
    }

    fn prepare_cleanup_after_delivery(&mut self) -> bool {
        self.cleanup.prepare_after_delivery()
    }

    async fn abort(&mut self) -> Result<(), DrafterRequestError> {
        let mut context = self.request_context.take();
        self.cleanup.run_abort(&self.bot, self.chat_id, &mut context).await
    }

    fn abort_request_possible(&self) -> bool {
        self.cleanup.cleanup_possible()
    }

    fn is_request_timeout(&self, error: &Self::Error) -> bool {
        matches!(error, DrafterRequestError::Timeout)
    }

    fn supports_request_scheduler(&self) -> bool {
        true
    }

    fn set_request_context(&mut self, context: Option<DrafterRequestContext>) {
        self.request_context = context;
    }

    fn classify_error(
        &self,
        operation: DrafterOperation,
        error: &DrafterRequestError,
    ) -> DrafterErrorDisposition {
        let operation = if self.cleanup.preview_message_id().is_none()
            && matches!(operation, DrafterOperation::Preview)
        {
            DrafterOperation::PreviewFirstSend
        } else {
            operation
        };
        classify_request_error(operation, error)
    }

    fn take_cleanup_failure(&mut self) -> Option<CleanupFailure<Self::Error>> {
        self.cleanup.take_failure()
    }
}

/// Edit-in-place backend for plain text preview and plain final text.
pub struct EditInPlaceBackend<R> {
    bot: R,
    chat_id: ChatId,
    preview_target: PreviewTarget,
    last_message: Option<Message>,
    last_fingerprint: Option<u64>,
    send_options: TelegramSendOptions,
    edit_options: TelegramEditOptions,
    abort_policy: EditAbortPolicy,
    request_context: Option<DrafterRequestContext>,
}

/// Policy for the preview message when an edit-in-place drafter is aborted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EditAbortPolicy {
    KeepPreview,
    DeletePreviewBestEffort,
}

impl<R> EditInPlaceBackend<R> {
    #[must_use]
    pub fn new(bot: R, chat_id: ChatId) -> Self {
        Self {
            bot,
            chat_id,
            preview_target: PreviewTarget::NotSent,
            last_message: None,
            last_fingerprint: None,
            send_options: TelegramSendOptions::default(),
            edit_options: TelegramEditOptions::default(),
            abort_policy: EditAbortPolicy::KeepPreview,
            request_context: None,
        }
    }

    #[must_use]
    pub fn reply_parameters(mut self, reply_parameters: ReplyParameters) -> Self {
        self.send_options.reply_parameters = Some(reply_parameters);
        self
    }

    #[must_use]
    pub fn message_thread_id(mut self, thread_id: ThreadId) -> Self {
        self.send_options.message_thread_id = Some(thread_id);
        self
    }

    /// Sets options for the message that will be edited in place.
    ///
    /// # Panics
    ///
    /// Panics if the options specify a business connection or ephemeral
    /// addressing (including legacy fields). This backend edits and deletes
    /// only ordinary messages.
    #[track_caller]
    #[must_use]
    pub fn send_options(mut self, options: TelegramSendOptions) -> Self {
        options.assert_ordinary_preview();
        self.send_options = options;
        self
    }

    /// Sets options for editing the ordinary preview.
    ///
    /// # Panics
    ///
    /// Panics if the options specify a business connection. The preview
    /// is identified by its ordinary chat and message IDs.
    #[track_caller]
    #[must_use]
    pub fn edit_options(mut self, options: TelegramEditOptions) -> Self {
        options.assert_ordinary_preview();
        self.edit_options = options;
        self
    }

    #[must_use]
    pub fn abort_policy(mut self, policy: EditAbortPolicy) -> Self {
        self.abort_policy = policy;
        self
    }
}

fn fingerprint(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

impl<R> DrafterBackend for EditInPlaceBackend<R>
where
    R: Requester<Err = RequestError> + Clone + Send + Sync + 'static,
    R::SendMessage: Send,
    R::EditMessageText: Send,
    R::DeleteMessage: Send,
{
    type Preview = String;
    type Final = String;
    type SegmentOutput = Message;
    type Output = Message;
    type Error = DrafterRequestError;

    fn capabilities(&self) -> DrafterCapabilities {
        DrafterCapabilities {
            mode: DrafterMode::EditInPlace,
            expires_without_refresh: false,
            supports_draft_thinking: false,
            supports_rich_preview: false,
        }
    }

    fn rate_limit_key(&self) -> DrafterRateLimitKey {
        DrafterRateLimitKey { chat_id: self.chat_id }
    }

    fn preview_message_id(&self) -> Option<MessageId> {
        self.preview_target.addressable().map(|id| MessageId(id.get()))
    }

    async fn update(&mut self, preview: String) -> Result<PreviewAck, DrafterRequestError> {
        let already_accepted = self.preview_target == PreviewTarget::AcceptedWithoutId;
        self.update_outcome(preview).await?;
        if already_accepted {
            Err(no_addressable_preview())
        } else {
            Ok(PreviewAck)
        }
    }

    async fn update_outcome(
        &mut self,
        preview: String,
    ) -> Result<PreviewOutcome, DrafterRequestError> {
        let mut context = self.request_context.take();
        if self.preview_target.blocks_request(&mut context).await {
            return Ok(PreviewOutcome::AcceptedWithoutId);
        }
        let current_fingerprint = fingerprint(&preview);
        if self.last_fingerprint == Some(current_fingerprint) {
            cancel_unused_context(context).await;
            return Ok(self.preview_target.outcome());
        }
        let result = if let Some(message_id) = self.preview_target.addressable() {
            edit_text(
                &self.bot,
                self.chat_id,
                message_id,
                preview,
                &self.edit_options,
                &mut context,
            )
            .await
        } else {
            let message =
                send_text(&self.bot, self.chat_id, preview, &self.send_options, &mut context)
                    .await?;
            self.preview_target = PreviewTarget::from_accepted_id(message.id);
            if self.preview_target == PreviewTarget::AcceptedWithoutId {
                return Ok(PreviewOutcome::AcceptedWithoutId);
            }
            self.last_message = Some(message.clone());
            Ok(message)
        };
        match result {
            Ok(message) => {
                self.last_message = Some(message);
                self.last_fingerprint = Some(current_fingerprint);
                Ok(self.preview_target.outcome())
            }
            Err(error) if is_message_not_modified(&error) => {
                self.last_fingerprint = Some(current_fingerprint);
                Ok(self.preview_target.outcome())
            }
            Err(error) => Err(error),
        }
    }

    async fn commit_segment(
        &mut self,
        final_payload: &String,
    ) -> Result<Message, DrafterRequestError> {
        legacy_terminal(self.commit_segment_outcome(final_payload).await?)
    }

    async fn commit_segment_outcome(
        &mut self,
        final_payload: &String,
    ) -> Result<DrafterTerminalOutcome<Message>, DrafterRequestError> {
        let mut context = self.request_context.take();
        if self.preview_target.blocks_request(&mut context).await {
            return Ok(DrafterTerminalOutcome::AcceptedWithoutId);
        }
        let result = if let Some(message_id) = self.preview_target.addressable() {
            edit_text(
                &self.bot,
                self.chat_id,
                message_id,
                final_payload.clone(),
                &self.edit_options,
                &mut context,
            )
            .await
        } else {
            send_text(
                &self.bot,
                self.chat_id,
                final_payload.clone(),
                &self.send_options,
                &mut context,
            )
            .await
        };
        match result {
            Ok(message) => {
                self.preview_target = PreviewTarget::NotSent;
                self.last_message = None;
                self.last_fingerprint = None;
                Ok(DrafterTerminalOutcome::Acknowledged(message))
            }
            Err(error) if is_message_not_modified(&error) => {
                let Some(message) = self.last_message.take() else {
                    return Err(error);
                };
                self.preview_target = PreviewTarget::NotSent;
                self.last_fingerprint = None;
                Ok(DrafterTerminalOutcome::Acknowledged(message))
            }
            Err(error) => Err(error),
        }
    }

    async fn finish(&mut self, final_payload: &String) -> Result<Message, DrafterRequestError> {
        legacy_terminal(self.finish_outcome(final_payload).await?)
    }

    async fn finish_outcome(
        &mut self,
        final_payload: &String,
    ) -> Result<DrafterTerminalOutcome<Message>, DrafterRequestError> {
        let mut context = self.request_context.take();
        if self.preview_target.blocks_request(&mut context).await {
            return Ok(DrafterTerminalOutcome::AcceptedWithoutId);
        }
        let result = if let Some(message_id) = self.preview_target.addressable() {
            match edit_text(
                &self.bot,
                self.chat_id,
                message_id,
                final_payload.clone(),
                &self.edit_options,
                &mut context,
            )
            .await
            {
                Ok(message) => Ok(message),
                Err(error) if is_message_not_modified(&error) => {
                    self.last_message.clone().ok_or(error)
                }
                Err(error) => Err(error),
            }
        } else {
            send_text(
                &self.bot,
                self.chat_id,
                final_payload.clone(),
                &self.send_options,
                &mut context,
            )
            .await
        };
        result.map(DrafterTerminalOutcome::Acknowledged)
    }

    async fn abort(&mut self) -> Result<(), DrafterRequestError> {
        let mut context = self.request_context.take();
        if self.abort_policy != EditAbortPolicy::DeletePreviewBestEffort {
            cancel_unused_context(context).await;
            return Ok(());
        }
        let Some(message_id) = self.preview_target.addressable() else {
            cancel_unused_context(context).await;
            return Ok(());
        };
        let _ = delete_message(&self.bot, self.chat_id, message_id, &mut context).await;
        Ok(())
    }

    fn abort_request_possible(&self) -> bool {
        self.abort_policy == EditAbortPolicy::DeletePreviewBestEffort
            && self.preview_target.addressable().is_some()
    }

    fn is_request_timeout(&self, error: &Self::Error) -> bool {
        matches!(error, DrafterRequestError::Timeout)
    }

    fn may_skip_preview(&self) -> bool {
        true
    }

    fn preview_is_noop(&self, preview: &Self::Preview) -> bool {
        self.last_fingerprint == Some(fingerprint(preview))
    }

    fn supports_request_scheduler(&self) -> bool {
        true
    }

    fn set_request_context(&mut self, context: Option<DrafterRequestContext>) {
        self.request_context = context;
    }

    fn classify_error(
        &self,
        operation: DrafterOperation,
        error: &DrafterRequestError,
    ) -> DrafterErrorDisposition {
        let operation = if self.preview_target == PreviewTarget::NotSent
            && matches!(operation, DrafterOperation::Preview)
        {
            DrafterOperation::PreviewFirstSend
        } else {
            operation
        };
        classify_request_error(operation, error)
    }
}

/// Edit-in-place backend that keeps one rich message from preview to final.
/// Rich editing is currently exposed for the concrete `Bot`, whose multipart
/// request factory is available as an inherent method.
pub struct RichEditInPlaceBackend {
    bot: Bot,
    chat_id: ChatId,
    preview_target: PreviewTarget,
    last_message: Option<Message>,
    last_preview: Option<InputRichMessage>,
    send_options: TelegramSendOptions,
    edit_options: TelegramEditOptions,
    abort_policy: EditAbortPolicy,
    request_context: Option<DrafterRequestContext>,
}

impl RichEditInPlaceBackend {
    #[must_use]
    pub fn new(bot: Bot, chat_id: ChatId) -> Self {
        Self {
            bot,
            chat_id,
            preview_target: PreviewTarget::NotSent,
            last_message: None,
            last_preview: None,
            send_options: TelegramSendOptions::default(),
            edit_options: TelegramEditOptions::default(),
            abort_policy: EditAbortPolicy::KeepPreview,
            request_context: None,
        }
    }

    #[must_use]
    pub fn reply_parameters(mut self, reply_parameters: ReplyParameters) -> Self {
        self.send_options.reply_parameters = Some(reply_parameters);
        self
    }

    #[must_use]
    pub fn message_thread_id(mut self, thread_id: ThreadId) -> Self {
        self.send_options.message_thread_id = Some(thread_id);
        self
    }

    /// Sets options for the message that will be edited in place.
    ///
    /// # Panics
    ///
    /// Panics if the options specify a business connection or ephemeral
    /// addressing (including legacy fields). This backend edits and deletes
    /// only ordinary messages.
    #[track_caller]
    #[must_use]
    pub fn send_options(mut self, options: TelegramSendOptions) -> Self {
        options.assert_ordinary_preview();
        self.send_options = options;
        self
    }

    /// Sets options for editing the ordinary preview.
    ///
    /// # Panics
    ///
    /// Panics if the options specify a business connection. The preview
    /// is identified by its ordinary chat and message IDs.
    #[track_caller]
    #[must_use]
    pub fn edit_options(mut self, options: TelegramEditOptions) -> Self {
        options.assert_ordinary_preview();
        self.edit_options = options;
        self
    }

    #[must_use]
    pub fn abort_policy(mut self, policy: EditAbortPolicy) -> Self {
        self.abort_policy = policy;
        self
    }
}

impl DrafterBackend for RichEditInPlaceBackend {
    type Preview = InputRichMessage;
    type Final = InputRichMessage;
    type SegmentOutput = Message;
    type Output = Message;
    type Error = DrafterRequestError;

    fn capabilities(&self) -> DrafterCapabilities {
        DrafterCapabilities {
            mode: DrafterMode::EditInPlace,
            expires_without_refresh: false,
            supports_draft_thinking: false,
            supports_rich_preview: true,
        }
    }

    fn rate_limit_key(&self) -> DrafterRateLimitKey {
        DrafterRateLimitKey { chat_id: self.chat_id }
    }

    fn preview_message_id(&self) -> Option<MessageId> {
        self.preview_target.addressable().map(|id| MessageId(id.get()))
    }

    async fn update(
        &mut self,
        preview: InputRichMessage,
    ) -> Result<PreviewAck, DrafterRequestError> {
        let already_accepted = self.preview_target == PreviewTarget::AcceptedWithoutId;
        self.update_outcome(preview).await?;
        if already_accepted {
            Err(no_addressable_preview())
        } else {
            Ok(PreviewAck)
        }
    }

    async fn update_outcome(
        &mut self,
        preview: InputRichMessage,
    ) -> Result<PreviewOutcome, DrafterRequestError> {
        let mut context = self.request_context.take();
        if self.preview_target.blocks_request(&mut context).await {
            return Ok(PreviewOutcome::AcceptedWithoutId);
        }
        if self.last_preview.as_ref() == Some(&preview) {
            cancel_unused_context(context).await;
            return Ok(self.preview_target.outcome());
        }
        let result = if let Some(message_id) = self.preview_target.addressable() {
            edit_rich_text(
                &self.bot,
                self.chat_id,
                message_id,
                preview.clone(),
                &self.edit_options,
                &mut context,
            )
            .await
        } else {
            let message = send_rich(
                &self.bot,
                self.chat_id,
                preview.clone(),
                &self.send_options,
                &mut context,
            )
            .await?;
            self.preview_target = PreviewTarget::from_accepted_id(message.id);
            if self.preview_target == PreviewTarget::AcceptedWithoutId {
                return Ok(PreviewOutcome::AcceptedWithoutId);
            }
            Ok(message)
        };
        match result {
            Ok(message) => {
                self.last_message = Some(message);
                self.last_preview = Some(preview);
                Ok(self.preview_target.outcome())
            }
            Err(error) if is_message_not_modified(&error) => {
                self.last_preview = Some(preview);
                Ok(self.preview_target.outcome())
            }
            Err(error) => Err(error),
        }
    }

    async fn commit_segment(
        &mut self,
        final_payload: &InputRichMessage,
    ) -> Result<Message, DrafterRequestError> {
        legacy_terminal(self.commit_segment_outcome(final_payload).await?)
    }

    async fn commit_segment_outcome(
        &mut self,
        final_payload: &InputRichMessage,
    ) -> Result<DrafterTerminalOutcome<Message>, DrafterRequestError> {
        let mut context = self.request_context.take();
        if self.preview_target.blocks_request(&mut context).await {
            return Ok(DrafterTerminalOutcome::AcceptedWithoutId);
        }
        let result = if let Some(message_id) = self.preview_target.addressable() {
            match edit_rich_text(
                &self.bot,
                self.chat_id,
                message_id,
                final_payload.clone(),
                &self.edit_options,
                &mut context,
            )
            .await
            {
                Ok(message) => Ok(message),
                Err(error) if is_message_not_modified(&error) => {
                    self.last_message.clone().ok_or(error)
                }
                Err(error) => Err(error),
            }
        } else {
            send_rich(
                &self.bot,
                self.chat_id,
                final_payload.clone(),
                &self.send_options,
                &mut context,
            )
            .await
        };
        if result.is_ok() {
            self.preview_target = PreviewTarget::NotSent;
            self.last_message = None;
            self.last_preview = None;
        }
        result.map(DrafterTerminalOutcome::Acknowledged)
    }

    async fn finish(
        &mut self,
        final_payload: &InputRichMessage,
    ) -> Result<Message, DrafterRequestError> {
        legacy_terminal(self.finish_outcome(final_payload).await?)
    }

    async fn finish_outcome(
        &mut self,
        final_payload: &InputRichMessage,
    ) -> Result<DrafterTerminalOutcome<Message>, DrafterRequestError> {
        let mut context = self.request_context.take();
        if self.preview_target.blocks_request(&mut context).await {
            return Ok(DrafterTerminalOutcome::AcceptedWithoutId);
        }
        let result = if let Some(message_id) = self.preview_target.addressable() {
            match edit_rich_text(
                &self.bot,
                self.chat_id,
                message_id,
                final_payload.clone(),
                &self.edit_options,
                &mut context,
            )
            .await
            {
                Ok(message) => Ok(message),
                Err(error) if is_message_not_modified(&error) => {
                    self.last_message.clone().ok_or(error)
                }
                Err(error) => Err(error),
            }
        } else {
            send_rich(
                &self.bot,
                self.chat_id,
                final_payload.clone(),
                &self.send_options,
                &mut context,
            )
            .await
        };
        result.map(DrafterTerminalOutcome::Acknowledged)
    }

    async fn abort(&mut self) -> Result<(), DrafterRequestError> {
        let mut context = self.request_context.take();
        if self.abort_policy != EditAbortPolicy::DeletePreviewBestEffort {
            cancel_unused_context(context).await;
            return Ok(());
        }
        let Some(message_id) = self.preview_target.addressable() else {
            cancel_unused_context(context).await;
            return Ok(());
        };
        let _ = delete_message(&self.bot, self.chat_id, message_id, &mut context).await;
        Ok(())
    }

    fn abort_request_possible(&self) -> bool {
        self.abort_policy == EditAbortPolicy::DeletePreviewBestEffort
            && self.preview_target.addressable().is_some()
    }

    fn is_request_timeout(&self, error: &Self::Error) -> bool {
        matches!(error, DrafterRequestError::Timeout)
    }

    fn may_skip_preview(&self) -> bool {
        true
    }

    fn preview_is_noop(&self, preview: &Self::Preview) -> bool {
        self.last_preview.as_ref() == Some(preview)
    }

    fn supports_request_scheduler(&self) -> bool {
        true
    }

    fn set_request_context(&mut self, context: Option<DrafterRequestContext>) {
        self.request_context = context;
    }

    fn classify_error(
        &self,
        operation: DrafterOperation,
        error: &DrafterRequestError,
    ) -> DrafterErrorDisposition {
        let operation = if self.preview_target == PreviewTarget::NotSent
            && matches!(operation, DrafterOperation::Preview)
        {
            DrafterOperation::PreviewFirstSend
        } else {
            operation
        };
        classify_request_error(operation, error)
    }
}

pub type NativeTextDrafterBackend<R> = NativeTextBackend<R>;
pub type NativeRichDrafterBackend<R> = NativeRichBackend<R>;
pub type StatusEditThenSendFinalBackend<R> = StatusThenRichBackend<R>;
pub type StatusTextDrafterBackend<R> = StatusThenTextBackend<R>;

pub type SnapshotDrafter<P, B, L> = (Drafter<ReplacePreview<P>, B, L>, DraftSink<P>);

/// Policy helper for applications that choose a backend from a known chat
/// kind before constructing the worker.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TelegramDrafterPolicy {
    NativeInPrivateStatusInChats,
    /// Require native drafts and reject non-private targets.
    NativeOnly,
    EditInPlaceOnly,
    StatusThenFinalOnly,
}

impl TelegramDrafterPolicy {
    /// Select a mode and reject a target that cannot support it.
    ///
    /// Native Telegram drafts accept only private-chat recipients. Use this
    /// checked method when the policy is selected from an actual Telegram
    /// chat, rather than relying on the type-level `UserId` boundary alone.
    pub const fn try_mode_for(self, is_private_chat: bool) -> Result<DrafterMode, DraftStartError> {
        if matches!(self, Self::NativeOnly) && !is_private_chat {
            return Err(DraftStartError::UnsupportedTarget(
                "native Telegram drafts require a private chat",
            ));
        }
        Ok(self.mode_for(is_private_chat))
    }

    #[must_use]
    pub const fn mode_for(self, is_private_chat: bool) -> DrafterMode {
        match self {
            Self::NativeInPrivateStatusInChats if is_private_chat => DrafterMode::NativeDraft,
            Self::NativeInPrivateStatusInChats => DrafterMode::StatusEditThenSendFinal,
            Self::NativeOnly => DrafterMode::NativeDraft,
            Self::EditInPlaceOnly => DrafterMode::EditInPlace,
            Self::StatusThenFinalOnly => DrafterMode::StatusEditThenSendFinal,
        }
    }
}

fn native_target_out_of_range(_: UserIdOutOfChatRange) -> DraftStartError {
    DraftStartError::UnsupportedTarget("native draft user identifier does not fit in a chat ID")
}

/// Small constructor facade for the standard Telegram backends.
pub struct TelegramDrafter;

impl TelegramDrafter {
    pub fn native_text<R, L>(
        bot: R,
        chat_id: UserId,
        config: DraftConfig,
        limiter: L,
    ) -> Result<SnapshotDrafter<String, NativeTextBackend<R>, L>, DraftStartError>
    where
        R: Requester<Err = RequestError> + Clone + Send + Sync + 'static,
        R::SendMessageDraft: Send,
        R::SendMessage: Send,
        L: super::DrafterRateLimiter,
    {
        Drafter::snapshots(
            NativeTextBackend::new(bot, chat_id).map_err(native_target_out_of_range)?,
            limiter,
            config,
        )
    }

    /// Native text drafter with explicit send and draft options.
    pub fn native_text_with_options<R, L>(
        bot: R,
        chat_id: UserId,
        config: DraftConfig,
        limiter: L,
        send_options: TelegramSendOptions,
        draft_options: TelegramDraftOptions,
    ) -> Result<SnapshotDrafter<String, NativeTextBackend<R>, L>, DraftStartError>
    where
        R: Requester<Err = RequestError> + Clone + Send + Sync + 'static,
        R::SendMessageDraft: Send,
        R::SendMessage: Send,
        L: super::DrafterRateLimiter,
    {
        Drafter::snapshots(
            NativeTextBackend::new(bot, chat_id)
                .map_err(native_target_out_of_range)?
                .send_options(send_options)
                .draft_options(draft_options),
            limiter,
            config,
        )
    }

    pub fn native_rich<R, L>(
        bot: R,
        chat_id: UserId,
        config: DraftConfig,
        limiter: L,
    ) -> Result<SnapshotDrafter<InputRichMessage, NativeRichBackend<R>, L>, DraftStartError>
    where
        R: Requester<Err = RequestError> + Clone + Send + Sync + 'static,
        R::SendRichMessageDraft: Send,
        R::SendRichMessage: Send,
        L: super::DrafterRateLimiter,
    {
        Drafter::snapshots(
            NativeRichBackend::new(bot, chat_id).map_err(native_target_out_of_range)?,
            limiter,
            config,
        )
    }

    /// Native rich-message drafter with explicit send and draft options.
    pub fn native_rich_with_options<R, L>(
        bot: R,
        chat_id: UserId,
        config: DraftConfig,
        limiter: L,
        send_options: TelegramSendOptions,
        draft_options: TelegramDraftOptions,
    ) -> Result<SnapshotDrafter<InputRichMessage, NativeRichBackend<R>, L>, DraftStartError>
    where
        R: Requester<Err = RequestError> + Clone + Send + Sync + 'static,
        R::SendRichMessageDraft: Send,
        R::SendRichMessage: Send,
        L: super::DrafterRateLimiter,
    {
        Drafter::snapshots(
            NativeRichBackend::new(bot, chat_id)
                .map_err(native_target_out_of_range)?
                .send_options(send_options)
                .draft_options(draft_options),
            limiter,
            config,
        )
    }

    pub fn edit_in_place<R, L>(
        bot: R,
        chat_id: ChatId,
        config: DraftConfig,
        limiter: L,
    ) -> Result<SnapshotDrafter<String, EditInPlaceBackend<R>, L>, DraftStartError>
    where
        R: Requester<Err = RequestError> + Clone + Send + Sync + 'static,
        R::SendMessage: Send,
        R::EditMessageText: Send,
        R::DeleteMessage: Send,
        L: super::DrafterRateLimiter,
    {
        Drafter::snapshots(EditInPlaceBackend::new(bot, chat_id), limiter, config)
    }

    pub fn edit_in_place_rich<L>(
        bot: Bot,
        chat_id: ChatId,
        config: DraftConfig,
        limiter: L,
    ) -> Result<SnapshotDrafter<InputRichMessage, RichEditInPlaceBackend, L>, DraftStartError>
    where
        L: super::DrafterRateLimiter,
    {
        Drafter::snapshots(RichEditInPlaceBackend::new(bot, chat_id), limiter, config)
    }

    pub fn status_then_rich<R, L>(
        bot: R,
        chat_id: ChatId,
        config: DraftConfig,
        limiter: L,
    ) -> Result<SnapshotDrafter<String, StatusThenRichBackend<R>, L>, DraftStartError>
    where
        R: Requester<Err = RequestError> + Clone + Send + Sync + 'static,
        R::SendMessage: Send,
        R::EditMessageText: Send,
        R::SendRichMessage: Send,
        R::DeleteMessage: Send,
        L: super::DrafterRateLimiter,
    {
        Drafter::snapshots(StatusThenRichBackend::new(bot, chat_id), limiter, config)
    }

    pub fn status_then_text<R, L>(
        bot: R,
        chat_id: ChatId,
        config: DraftConfig,
        limiter: L,
    ) -> Result<SnapshotDrafter<String, StatusThenTextBackend<R>, L>, DraftStartError>
    where
        R: Requester<Err = RequestError> + Clone + Send + Sync + 'static,
        R::SendMessage: Send,
        R::EditMessageText: Send,
        R::DeleteMessage: Send,
        L: super::DrafterRateLimiter,
    {
        Drafter::snapshots(StatusThenTextBackend::new(bot, chat_id), limiter, config)
    }

    /// Creates a native text drafter with a limiter owned only by this drafter.
    ///
    /// Prefer [`Self::native_text`] with one bot-scoped limiter shared by all
    /// drafters when several workers use the same bot token.
    pub fn native_text_with_isolated_limiter<R>(
        bot: R,
        chat_id: UserId,
        config: DraftConfig,
    ) -> Result<SnapshotDrafter<String, NativeTextBackend<R>, InProcessRateLimiter>, DraftStartError>
    where
        R: Requester<Err = RequestError> + Clone + Send + Sync + 'static,
        R::SendMessageDraft: Send,
        R::SendMessage: Send,
    {
        Self::native_text(bot, chat_id, config, InProcessRateLimiter::default())
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        thread,
        time::Duration,
    };

    use teloxide_core::{
        requests::Requester,
        types::{InlineKeyboardButton, MessageId, ThreadId},
    };

    use super::*;

    fn read_mock_request(stream: &mut TcpStream) -> Vec<u8> {
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut request = Vec::new();
        let mut buffer = [0_u8; 4096];
        loop {
            let count = stream.read(&mut buffer).unwrap();
            assert_ne!(count, 0, "mock client closed before the request was complete");
            request.extend_from_slice(&buffer[..count]);
            assert!(request.len() <= 64 * 1024, "oversize mock request");
            let Some(header_end) = request.windows(4).position(|part| part == b"\r\n\r\n") else {
                continue;
            };
            let header_end = header_end + 4;
            let headers = std::str::from_utf8(&request[..header_end]).unwrap();
            let content_length = headers
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().unwrap())
                })
                .expect("mock request uses Content-Length");
            if request.len() >= header_end + content_length {
                request.truncate(header_end + content_length);
                return request;
            }
        }
    }

    fn status_test_server() -> (String, thread::JoinHandle<Vec<Vec<u8>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let server = thread::spawn(move || {
            let mut requests = Vec::new();
            for index in 0..10 {
                let deadline = std::time::Instant::now() + Duration::from_secs(5);
                let mut stream = loop {
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            assert!(std::time::Instant::now() < deadline, "missing mock request");
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(err) => panic!("mock accept failed: {err}"),
                    }
                };
                stream.set_nonblocking(false).unwrap();
                stream.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
                requests.push(read_mock_request(&mut stream));
                let message_id = if index < 5 { 42 } else { 43 };
                let (status, body) = match index % 5 {
                    0 | 1 => {
                        let text = if index % 5 == 0 { "preview" } else { "preview edited" };
                        (
                            "200 OK",
                            serde_json::json!({
                                "ok": true,
                                "result": {
                                    "message_id": message_id,
                                    "date": 1700000000,
                                    "chat": {"id": 1, "type": "private", "first_name": "Test"},
                                    "text": text
                                }
                            })
                            .to_string(),
                        )
                    }
                    3 => (
                        "400 Bad Request",
                        r#"{"ok":false,"error_code":400,"description":"Bad Request: message to edit not found"}"#.to_owned(),
                    ),
                    // Repeated edit, or deliberate fault injection on a fresh send.
                    _ => (
                        "400 Bad Request",
                        r#"{"ok":false,"error_code":400,"description":"Bad Request: message is not modified: specified new message content and reply markup are exactly the same as a current content and reply markup of the message"}"#.to_owned(),
                    ),
                };
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: \
                     {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
                .unwrap();
            }
            requests
        });
        (format!("http://{address}"), server)
    }

    fn request_field(request: &[u8], field: &str) -> String {
        let body_start = request.windows(4).position(|part| part == b"\r\n\r\n").unwrap() + 4;
        if let Ok(body) = serde_json::from_slice::<serde_json::Value>(&request[body_start..]) {
            let value = &body[field];
            return value
                .as_str()
                .map(str::to_owned)
                .or_else(|| value.as_i64().map(|number| number.to_string()))
                .expect("JSON request field is a string or integer");
        }
        let request = String::from_utf8_lossy(request);
        let marker = format!("name=\"{field}\"\r\n\r\n");
        let start = request
            .find(&marker)
            .unwrap_or_else(|| panic!("multipart field {field} absent from request: {request}"))
            + marker.len();
        request[start..].split("\r\n").next().unwrap().to_owned()
    }

    async fn exercise_status_preview<B>(mut backend: B, mut fresh: B, id: MessageId)
    where
        B: DrafterBackend<Preview = String, Error = DrafterRequestError>,
    {
        backend.update("preview".to_owned()).await.unwrap();
        assert_eq!(backend.preview_message_id(), Some(id));
        backend.update("preview edited".to_owned()).await.unwrap();
        assert_eq!(backend.preview_message_id(), Some(id));
        backend.update("preview edited".to_owned()).await.unwrap();
        assert_eq!(backend.preview_message_id(), Some(id));

        let error = backend.update("missing preview".to_owned()).await.unwrap_err();
        assert!(matches!(
            error,
            DrafterRequestError::Inner(RequestError::Api(ApiError::MessageToEditNotFound))
        ));
        assert_eq!(backend.preview_message_id(), Some(id));

        // Synthetic first-send fault: only an edit may normalize this error.
        let error = fresh.update("first send".to_owned()).await.unwrap_err();
        assert!(is_message_not_modified(&error));
        assert_eq!(fresh.preview_message_id(), None);
    }

    #[tokio::test]
    async fn status_text_and_rich_preview_send_then_edit_the_same_message() {
        let (api_url, server) = status_test_server();
        let bot = Bot::new("123:test").set_api_url(api_url.parse().unwrap());

        exercise_status_preview(
            StatusThenTextBackend::new(bot.clone(), ChatId(1)),
            StatusThenTextBackend::new(bot.clone(), ChatId(1)),
            MessageId(42),
        )
        .await;
        exercise_status_preview(
            StatusThenRichBackend::new(bot.clone(), ChatId(1)),
            StatusThenRichBackend::new(bot, ChatId(1)),
            MessageId(43),
        )
        .await;

        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 10);
        for (group, id) in requests.chunks_exact(5).zip(["42", "43"]) {
            let expected = [
                ("/sendmessage ", "preview"),
                ("/editmessagetext ", "preview edited"),
                ("/editmessagetext ", "preview edited"),
                ("/editmessagetext ", "missing preview"),
                ("/sendmessage ", "first send"),
            ];
            for (request, (method, text)) in group.iter().zip(expected) {
                let path = String::from_utf8_lossy(request);
                assert!(path.lines().next().unwrap().to_ascii_lowercase().contains(method));
                assert_eq!(request_field(request, "chat_id"), "1");
                assert!(!path.contains("business_connection_id"));
                assert!(!path.contains("ephemeral_message_parameters"));
                assert_eq!(request_field(request, "text"), text);
                if method == "/editmessagetext " {
                    assert_eq!(request_field(request, "message_id"), id);
                }
            }
        }
    }

    #[test]
    fn text_send_options_are_applied_to_typed_request() {
        let options = TelegramSendOptions::default()
            .message_thread_id(ThreadId(MessageId(9)))
            .disable_notification(true)
            .protect_content(true)
            .parse_mode(ParseMode::Html)
            .reply_parameters(ReplyParameters::new(MessageId(4)))
            .ephemeral_message_parameters(
                EphemeralMessageParameters::new(UserId(7)).callback_query_id("query"),
            );
        let request = apply_text_send_options(
            Bot::new("token").send_message("preview").chat_id(ChatId(1)),
            &options,
        );

        assert_eq!(request.message_thread_id, Some(ThreadId(MessageId(9))));
        assert_eq!(request.disable_notification, Some(true));
        assert_eq!(request.protect_content, Some(true));
        assert_eq!(request.parse_mode, Some(ParseMode::Html));
        assert_eq!(request.reply_parameters, Some(ReplyParameters::new(MessageId(4))));
        assert_eq!(
            request.ephemeral_message_parameters,
            Some(EphemeralMessageParameters::new(UserId(7)).callback_query_id("query"))
        );

        let legacy = TelegramSendOptions::default()
            .receiver_user_id(UserId(8))
            .callback_query_id(CallbackQueryId("legacy".to_owned()));
        let rich_request = apply_rich_send_options(
            Bot::new("token")
                .send_rich_message(InputRichMessage::html("preview"))
                .chat_id(ChatId(1)),
            &legacy,
        );
        assert_eq!(
            rich_request.ephemeral_message_parameters,
            Some(EphemeralMessageParameters::new(UserId(8)).callback_query_id("legacy"))
        );
    }

    #[test]
    fn callback_only_send_options_apply_to_both_backends_and_keep_explicit_precedence() {
        let options = TelegramSendOptions::default()
            .callback_query_id(CallbackQueryId("callback".to_owned()));
        let text = apply_text_send_options(Bot::new("token").send_message("reply"), &options);
        let rich = apply_rich_send_options(
            Bot::new("token").send_rich_message(InputRichMessage::html("reply")),
            &options,
        );
        let expected = Some(EphemeralMessageParameters::reply("callback"));
        assert_eq!(text.ephemeral_message_parameters, expected);
        assert_eq!(rich.ephemeral_message_parameters, expected);
        let explicit =
            options.ephemeral_message_parameters(EphemeralMessageParameters::new(UserId(7)));
        let text = apply_text_send_options(Bot::new("token").send_message("reply"), &explicit);
        assert_eq!(
            text.ephemeral_message_parameters,
            Some(EphemeralMessageParameters::new(UserId(7)))
        );
    }

    #[test]
    fn status_cleanup_detaches_preview_before_admission() {
        let mut backend = StatusThenTextBackend::new(Bot::new("token"), ChatId(1));
        backend.cleanup.preview_target = PreviewTarget::from_accepted_id(MessageId(7));

        assert!(backend.cleanup_after_delivery_possible());
        assert!(backend.prepare_cleanup_after_delivery());
        assert_eq!(backend.cleanup.preview_message_id(), None);
        assert_eq!(backend.cleanup.pending_ids.front().copied(), NonZeroI32::new(7));
    }

    #[test]
    fn both_status_backends_share_keep_and_queue_semantics() {
        let mut rich = StatusThenRichBackend::new(Bot::new("token"), ChatId(1));
        let mut text = StatusThenTextBackend::new(Bot::new("token"), ChatId(1));
        for cleanup in [&mut rich.cleanup, &mut text.cleanup] {
            cleanup.preview_target = PreviewTarget::from_accepted_id(MessageId(17));
            cleanup.set_policy(StatusCleanup::Keep);
            assert!(!cleanup.cleanup_possible());
            assert!(!cleanup.prepare_after_delivery());
            assert_eq!(cleanup.preview_message_id(), Some(MessageId(17)));
            cleanup.set_policy(StatusCleanup::DeleteAfterFinalSuccess);
            assert!(cleanup.prepare_after_delivery());
            assert!(cleanup.prepare_after_delivery());
            assert_eq!(cleanup.preview_message_id(), None);
            assert_eq!(cleanup.pending_ids.iter().map(|id| id.get()).collect::<Vec<_>>(), [17]);
        }
    }

    type PreviewSetterCase<Options> = (&'static str, fn(Options));

    #[test]
    fn ordinary_preview_edit_setters_reject_business_options() {
        let options = TelegramEditOptions::default()
            .business_connection_id(BusinessConnectionId("fixture".to_owned()));
        let constructors: [PreviewSetterCase<TelegramEditOptions>; 4] = [
            ("status then text", |opts| {
                let _ = StatusThenTextBackend::new(Bot::new("token"), ChatId(1)).edit_options(opts);
            }),
            ("status then rich", |opts| {
                let _ = StatusThenRichBackend::new(Bot::new("token"), ChatId(1)).edit_options(opts);
            }),
            ("text edit-in-place", |opts| {
                let _ = EditInPlaceBackend::new(Bot::new("token"), ChatId(1)).edit_options(opts);
            }),
            ("rich edit-in-place", |opts| {
                let _ =
                    RichEditInPlaceBackend::new(Bot::new("token"), ChatId(1)).edit_options(opts);
            }),
        ];
        for (name, configure) in constructors {
            configure(TelegramEditOptions::default().parse_mode(ParseMode::Html));
            let failure = std::panic::catch_unwind(|| configure(options.clone())).expect_err(name);
            assert_eq!(
                failure.downcast_ref::<&str>().copied(),
                Some("business_connection_id cannot be used to edit an ordinary drafter preview"),
                "{name}",
            );
        }
    }

    #[test]
    fn ordinary_preview_send_setters_reject_nonordinary_options() {
        let constructors: [PreviewSetterCase<TelegramSendOptions>; 6] = [
            ("text shared options", |opts| {
                let _ = StatusThenTextBackend::new(Bot::new("token"), ChatId(1)).send_options(opts);
            }),
            ("text preview options", |opts| {
                let _ = StatusThenTextBackend::new(Bot::new("token"), ChatId(1))
                    .preview_send_options(opts);
            }),
            ("rich shared options", |opts| {
                let _ = StatusThenRichBackend::new(Bot::new("token"), ChatId(1)).send_options(opts);
            }),
            ("rich preview options", |opts| {
                let _ = StatusThenRichBackend::new(Bot::new("token"), ChatId(1))
                    .preview_send_options(opts);
            }),
            ("text edit-in-place", |opts| {
                let _ = EditInPlaceBackend::new(Bot::new("token"), ChatId(1)).send_options(opts);
            }),
            ("rich edit-in-place", |opts| {
                let _ =
                    RichEditInPlaceBackend::new(Bot::new("token"), ChatId(1)).send_options(opts);
            }),
        ];
        for (name, configure) in constructors {
            configure(TelegramSendOptions::default().disable_notification(true));
            for flags in 1_u8..16 {
                let is_set = |index: u8| flags & (1 << index) != 0;
                let options = TelegramSendOptions {
                    business_connection_id: is_set(0)
                        .then(|| BusinessConnectionId("fixture".to_owned())),
                    ephemeral_message_parameters: is_set(1)
                        .then(|| EphemeralMessageParameters::new(UserId(7))),
                    receiver_user_id: is_set(2).then_some(UserId(7)),
                    callback_query_id: is_set(3).then(|| CallbackQueryId("fixture".to_owned())),
                    ..TelegramSendOptions::default()
                };
                let failure = std::panic::catch_unwind(|| configure(options)).unwrap_err();
                let expected = if is_set(0) {
                    "business_connection_id cannot be used with an ordinary drafter preview"
                } else {
                    "ephemeral send options cannot be used with an ordinary drafter preview"
                };
                assert_eq!(
                    failure.downcast_ref::<&str>().copied(),
                    Some(expected),
                    "{name}: {flags:04b}",
                );
            }
        }
    }

    #[test]
    fn status_final_send_keeps_nonordinary_options_out_of_preview() {
        let bot = Bot::new("token");
        let business = BusinessConnectionId("fixture".to_owned());
        let ephemeral = EphemeralMessageParameters::new(UserId(7));
        let cases = [
            (
                TelegramSendOptions::default().business_connection_id(business.clone()),
                Some(business),
                None,
            ),
            (
                TelegramSendOptions::default().ephemeral_message_parameters(ephemeral.clone()),
                None,
                Some(ephemeral),
            ),
        ];
        for (options, business, ephemeral) in cases {
            let text = StatusThenTextBackend::new(bot.clone(), ChatId(1))
                .final_send_options(options.clone());
            let rich =
                StatusThenRichBackend::new(bot.clone(), ChatId(1)).final_send_options(options);

            for preview in [&text.preview_send_options, &rich.preview_send_options] {
                assert!(preview.business_connection_id.is_none());
                assert!(preview.effective_ephemeral_parameters().is_none());
            }
            let text = apply_text_send_options(
                bot.send_message("final").chat_id(ChatId(1)),
                &text.final_send_options,
            );
            let rich = apply_rich_send_options(
                bot.send_rich_message(InputRichMessage::html("final")).chat_id(ChatId(1)),
                &rich.final_send_options,
            );
            assert_eq!(text.business_connection_id, business);
            assert_eq!(rich.business_connection_id, business);
            assert_eq!(text.ephemeral_message_parameters, ephemeral);
            assert_eq!(rich.ephemeral_message_parameters, ephemeral);
        }
    }

    #[test]
    fn status_preview_options_drop_final_only_fields() {
        let options = TelegramSendOptions::default()
            .ephemeral_message_parameters(EphemeralMessageParameters::new(UserId(7)))
            .receiver_user_id(UserId(8))
            .callback_query_id(CallbackQueryId("legacy".to_owned()))
            .allow_paid_broadcast(true)
            .message_effect_id(EffectId("effect".to_owned()))
            .suggested_post_parameters(SuggestedPostParameters { price: None, send_date: None })
            .reply_markup(ReplyMarkup::inline_kb(std::iter::empty::<Vec<InlineKeyboardButton>>()));
        let preview_options = options.preview_safe();

        assert_eq!(preview_options.ephemeral_message_parameters, None);
        assert_eq!(preview_options.receiver_user_id, None);
        assert_eq!(preview_options.callback_query_id, None);
        assert_eq!(preview_options.allow_paid_broadcast, None);
        assert_eq!(preview_options.message_effect_id, None);
        assert_eq!(preview_options.suggested_post_parameters, None);
        assert_eq!(preview_options.reply_markup, None);
    }

    #[test]
    fn status_reply_parameters_are_shared_by_preview_and_final() {
        let reply_parameters = ReplyParameters::new(MessageId(7));
        let text_backend = StatusThenTextBackend::new(Bot::new("token"), ChatId(1))
            .reply_parameters(reply_parameters.clone());
        let rich_backend = StatusThenRichBackend::new(Bot::new("token"), ChatId(1))
            .reply_parameters(reply_parameters.clone());

        assert_eq!(
            text_backend.preview_send_options.reply_parameters,
            Some(reply_parameters.clone())
        );
        assert_eq!(
            text_backend.final_send_options.reply_parameters,
            Some(reply_parameters.clone())
        );
        assert_eq!(
            rich_backend.preview_send_options.reply_parameters,
            Some(reply_parameters.clone())
        );
        assert_eq!(rich_backend.final_send_options.reply_parameters, Some(reply_parameters));
    }

    #[test]
    fn draft_and_edit_options_are_applied_to_typed_requests() {
        let draft_options = TelegramDraftOptions::default()
            .message_thread_id(ThreadId(MessageId(3)))
            .parse_mode(ParseMode::Html)
            .stop_button()
            .preserve_on_stop();
        let draft = apply_draft_options(
            Bot::new("token").send_message_draft(UserId(1), 7).text("preview"),
            &draft_options,
        );
        assert_eq!(draft.message_thread_id, Some(ThreadId(MessageId(3))));
        assert_eq!(draft.parse_mode, Some(ParseMode::Html));
        assert_eq!(draft.can_stop, Some(true));
        assert_eq!(draft.keep_on_stop, Some(true));

        let rich_draft = apply_rich_draft_options(
            Bot::new("token").send_rich_message_draft(
                UserId(1),
                7,
                InputRichMessage::html("preview"),
            ),
            &draft_options,
        );
        assert_eq!(rich_draft.can_stop, Some(true));
        assert_eq!(rich_draft.keep_on_stop, Some(true));

        let edit_options = TelegramEditOptions::default().parse_mode(ParseMode::Html);
        let edit = apply_edit_options(
            Bot::new("token").edit_message_text(ChatId(1), MessageId(2), "preview"),
            &edit_options,
        );
        assert_eq!(edit.parse_mode, Some(ParseMode::Html));

        let business = BusinessConnectionId("fixture".to_owned());
        let edit = apply_edit_options(
            Bot::new("token").edit_message_text(ChatId(1), MessageId(2), "preview"),
            &edit_options.business_connection_id(business.clone()),
        );
        assert_eq!(edit.business_connection_id, Some(business));
    }

    #[tokio::test]
    async fn native_generation_can_be_matched_and_stopped_through_handle() {
        let (drafter, _sink) = TelegramDrafter::native_text_with_options(
            Bot::new("token"),
            UserId(7),
            DraftConfig::default(),
            InProcessRateLimiter::default(),
            TelegramSendOptions::default(),
            TelegramDraftOptions::default().stop_button(),
        )
        .unwrap();
        let generation = drafter.generation().expect("native backend generation");
        let handle = drafter.handle();
        assert_eq!(handle.generation(), Some(generation));

        let update: teloxide_core::types::MessageGenerationStopped =
            serde_json::from_value(serde_json::json!({
                "chat": {"id": 7, "type": "private", "first_name": "User"},
                "draft_id": generation.draft_id.get()
            }))
            .unwrap();
        assert!(handle.matches_generation_stopped(&update));
        handle.stop().await.unwrap();
        assert_eq!(handle.generation(), None);
        drop(drafter);
    }

    #[test]
    fn rich_edit_backend_keeps_one_rich_message() {
        let backend = RichEditInPlaceBackend::new(Bot::new("token"), ChatId(1));
        let capabilities = backend.capabilities();

        assert_eq!(capabilities.mode, DrafterMode::EditInPlace);
        assert!(capabilities.supports_rich_preview);
        assert!(!capabilities.supports_draft_thinking);
    }

    #[test]
    fn segment_commit_network_failure_is_not_retry_safe() {
        let error = RequestError::Io(std::io::Error::other("connection lost").into());
        let disposition = classify_request_error(
            DrafterOperation::SegmentCommit,
            &DrafterRequestError::Inner(error),
        );

        assert_eq!(disposition.delivery, DeliveryCertainty::Unknown);
        assert_eq!(disposition.class, DrafterErrorClass::Transient { retry_safe: false });
    }

    #[test]
    fn ambiguous_server_failure_is_not_safe_to_retry_visible_sends() {
        for operation in [
            DrafterOperation::PreviewFirstSend,
            DrafterOperation::SegmentCommit,
            DrafterOperation::Final,
        ] {
            let error = DrafterRequestError::Inner(RequestError::Api(ApiError::ServerFailure(503)));
            let disposition = classify_request_error(operation, &error);
            assert_eq!(disposition.delivery, DeliveryCertainty::Unknown);
            assert_eq!(disposition.class, DrafterErrorClass::Transient { retry_safe: false });
        }
    }

    #[test]
    fn local_serialization_failure_is_invalid_and_not_attempted() {
        let error = RequestError::Serialization(
            serde_json::from_slice::<serde_json::Value>(b"\xff").unwrap_err().into(),
        );
        let disposition =
            classify_request_error(DrafterOperation::Final, &DrafterRequestError::Inner(error));

        assert_eq!(disposition.delivery, DeliveryCertainty::NotAttempted);
        assert_eq!(disposition.class, DrafterErrorClass::InvalidPayload);
    }

    #[test]
    fn native_drafters_reject_unrepresentable_final_targets_before_start() {
        let over = UserId((i64::MAX as u64) + 1);
        assert!(
            matches!(NativeTextBackend::new((), over), Err(UserIdOutOfChatRange(id)) if id == over)
        );
        assert!(
            matches!(NativeRichBackend::new((), over), Err(UserIdOutOfChatRange(id)) if id == over)
        );
        assert!(matches!(
            TelegramDrafter::native_text(
                Bot::new("token"),
                over,
                DraftConfig::default(),
                InProcessRateLimiter::default()
            ),
            Err(DraftStartError::UnsupportedTarget(_))
        ));
        assert!(matches!(
            TelegramDrafter::native_rich(
                Bot::new("token"),
                over,
                DraftConfig::default(),
                InProcessRateLimiter::default()
            ),
            Err(DraftStartError::UnsupportedTarget(_))
        ));
        let at_max = UserId(i64::MAX as u64);
        let text = NativeTextBackend::new(Bot::new("token"), at_max).unwrap();
        let rich = NativeRichBackend::new(Bot::new("token"), at_max).unwrap();
        let expected = DrafterRateLimitKey { chat_id: ChatId(i64::MAX) };
        assert_eq!(text.rate_limit_key(), expected);
        assert_eq!(rich.rate_limit_key(), expected);
    }

    #[test]
    fn checked_policy_rejects_native_only_for_non_private_chat() {
        assert_eq!(
            TelegramDrafterPolicy::NativeInPrivateStatusInChats.try_mode_for(false).unwrap(),
            DrafterMode::StatusEditThenSendFinal
        );
        assert_eq!(
            TelegramDrafterPolicy::NativeOnly.try_mode_for(true).unwrap(),
            DrafterMode::NativeDraft
        );
        assert!(matches!(
            TelegramDrafterPolicy::NativeOnly.try_mode_for(false),
            Err(DraftStartError::UnsupportedTarget(_))
        ));
    }
}
