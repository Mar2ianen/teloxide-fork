#![allow(clippy::large_enum_variant)]
use serde::{
    de::{Error as _, IgnoredAny, MapAccess, Visitor},
    ser::Error as _,
    Deserialize, Deserializer as _, Serialize, Serializer,
};
use serde_json::{value::RawValue, Value};

use super::{
    message::wire::{capture_depth_error, depth_as_serde_error, DecodeFailure},
    update_policy::{self, StoredUpdateAction, StoredUpdateWireKind, UpdateIdState},
};
use crate::types::{
    BotSubscriptionUpdated, BusinessConnection, BusinessMessagesDeleted, CallbackQuery, Chat,
    ChatBoostRemoved, ChatBoostUpdated, ChatJoinRequest, ChatMemberUpdated, ChosenInlineResult,
    InlineQuery, ManagedBotUpdated, Message, MessageGenerationStopped, MessageReactionCountUpdated,
    MessageReactionUpdated, PaidMediaPurchased, Poll, PollAnswer, PreCheckoutQuery,
    SharedWidgetQuery, ShippingQuery, UniqueJsonValue, User, WidgetQuery,
};

/// This [object] represents an incoming update.
///
/// [The official docs](https://core.telegram.org/bots/api#update).
///
/// [object]: https://core.telegram.org/bots/api#available-types
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Update {
    /// The update‘s unique identifier. Update identifiers start from a certain
    /// positive number and increase sequentially. This ID becomes especially
    /// handy if you’re using webhooks, since it allows you to ignore
    /// repeated updates or to restore the correct update sequence, should
    /// they get out of order. If there are no new updates for at least a
    /// week, then identifier of the next update will be chosen randomly
    /// instead of sequentially.
    #[serde(rename = "update_id")]
    pub id: UpdateId,

    #[serde(flatten)]
    pub kind: UpdateKind,
}

impl<'de> Deserialize<'de> for Update {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct UpdateVisitor;

        impl<'de> Visitor<'de> for UpdateVisitor {
            type Value = Update;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("an update object with one valid update_id")
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut id_state = UpdateIdState::Missing;
                let mut fields = serde_json::Map::new();
                while let Some(key) = map.next_key::<String>()? {
                    if key == "update_id" {
                        if !update_policy::update_id_may_be_set(id_state) {
                            return Err(A::Error::custom("duplicate decoded JSON object key"));
                        }
                        let id = map.next_value::<UpdateId>()?;
                        id_state = update_policy::observe_update_id(id_state, id.0);
                    } else {
                        if fields.contains_key(&key) {
                            return Err(A::Error::custom("duplicate decoded JSON object key"));
                        }
                        let UniqueJsonValue(value) = map.next_value::<UniqueJsonValue>()?;
                        fields.insert(key, value);
                    }
                }

                let id = update_policy::update_id_value(id_state)
                    .ok_or_else(|| A::Error::custom("an update is missing update_id"))?;
                Ok(Update {
                    id: UpdateId(id),
                    kind: decode_update_kind(fields).map_err(depth_as_serde_error)?,
                })
            }
        }

        stacker::maybe_grow(256 * 1024, 1024 * 1024, || deserializer.deserialize_map(UpdateVisitor))
    }
}

/// An identifier of a telegram update.
///
/// See [`Update::id`] for more information.
#[derive(Clone, Copy)]
#[derive(Debug)]
#[derive(PartialEq, Eq, PartialOrd, Ord, Hash)]
#[derive(Serialize, Deserialize)]
#[serde(transparent)]
pub struct UpdateId(pub u32);

#[derive(Clone, PartialEq)]
pub enum UpdateKind {
    // NB: When adding new variants, don't forget to update
    //     - `AllowedUpdate`
    //     - `Update::user`
    //     - `Update::chat`
    //     - `DpHandlerDescription::full_set`
    //     - `dispatching/filter_ext.rs`
    /// New incoming message of any kind — text, photo, sticker, etc.
    Message(Message),

    /// New version of a message that is known to the bot and was edited.
    EditedMessage(Message),

    /// New incoming channel post of any kind — text, photo, sticker, etc.
    ChannelPost(Message),

    /// New version of a channel post that is known to the bot and was edited.
    EditedChannelPost(Message),

    /// New guest message.
    GuestMessage(Message),

    /// The bot was connected to or disconnected from a business account, or a
    /// user edited an existing connection with the bot
    BusinessConnection(BusinessConnection),

    /// New non-service message from a connected business account
    BusinessMessage(Message),

    /// New version of a message from a connected business account
    EditedBusinessMessage(Message),

    /// Messages were deleted from a connected business account
    DeletedBusinessMessages(BusinessMessagesDeleted),

    /// A managed bot was created, or token or owner of a managed bot was
    /// changed.
    ManagedBot(ManagedBotUpdated),

    /// A user payment subscription changed.
    Subscription(BotSubscriptionUpdated),

    /// A reaction to a message was changed by a user. The bot must be an
    /// administrator in the chat and must explicitly specify
    /// [`AllowedUpdate::MessageReaction`] in the list of `allowed_updates`
    /// to receive these updates. The update isn't received for reactions
    /// set by bots.
    ///
    /// [`AllowedUpdate::MessageReaction`]: crate::types::AllowedUpdate::MessageReaction
    MessageReaction(MessageReactionUpdated),

    /// Reactions to a message with anonymous reactions were changed. The bot
    /// must be an administrator in the chat and must explicitly specify
    /// [`AllowedUpdate::MessageReactionCount`] in the list of `allowed_updates`
    /// to receive these updates. The updates are grouped and can be sent
    /// with delay up to a few minutes.
    ///
    /// [`AllowedUpdate::MessageReactionCount`]: crate::types::AllowedUpdate::MessageReactionCount
    MessageReactionCount(MessageReactionCountUpdated),

    /// New incoming [inline] query.
    ///
    /// [inline]: https://core.telegram.org/bots/api#inline-mode
    InlineQuery(InlineQuery),

    /// The result of an [inline] query that was chosen by a user and sent to
    /// their chat partner. Please see our documentation on the [feedback
    /// collecting] for details on how to enable these updates for your bot.
    ///
    /// [inline]: https://core.telegram.org/bots/api#inline-mode
    /// [feedback collecting]: https://core.telegram.org/bots/inline#collecting-feedback
    ChosenInlineResult(ChosenInlineResult),

    /// New incoming callback query.
    CallbackQuery(CallbackQuery),

    /// New incoming shipping query. Only for invoices with flexible price.
    ShippingQuery(ShippingQuery),

    /// New incoming pre-checkout query. Contains full information about
    /// checkout.
    PreCheckoutQuery(PreCheckoutQuery),

    /// A user purchased paid media with a non-empty payload sent by the bot in
    /// a non-channel chat
    PurchasedPaidMedia(PaidMediaPurchased),

    /// New poll state. Bots receive only updates about stopped polls and
    /// polls, which are sent by the bot.
    Poll(Poll),

    /// A user changed their answer in a non-anonymous poll. Bots receive new
    /// votes only in polls that were sent by the bot itself.
    PollAnswer(PollAnswer),

    /// The bot's chat member status was updated in a chat. For private chats,
    /// this update is received only when the bot is blocked or unblocked by the
    /// user.
    MyChatMember(ChatMemberUpdated),

    /// A chat member's status was updated in a chat. The bot must be an
    /// administrator in the chat and must explicitly specify
    /// [`AllowedUpdate::ChatMember`] in the list of `allowed_updates` to
    /// receive these updates.
    ///
    /// [`AllowedUpdate::ChatMember`]: crate::types::AllowedUpdate::ChatMember
    ChatMember(ChatMemberUpdated),

    /// A request to join the chat has been sent. The bot must have the
    /// can_invite_users administrator right in the chat to receive these
    /// updates.
    ChatJoinRequest(ChatJoinRequest),

    /// A chat boost was added or changed. The bot must be an administrator in
    /// the chat to receive these updates.
    ChatBoost(ChatBoostUpdated),

    /// A boost was removed from a chat. The bot must be an administrator in the
    /// chat to receive these updates.
    RemovedChatBoost(ChatBoostRemoved),

    /// A user stopped generation of a streamed message draft.
    StoppedMessageGeneration(MessageGenerationStopped),
    /// Query from a widget in a message sent by or via the bot.
    WidgetQuery(WidgetQuery),
    /// Query from a forwarded shared widget.
    SharedWidgetQuery(SharedWidgetQuery),

    /// An error that happened during deserialization.
    ///
    /// This allows `teloxide` to continue working even if telegram adds a new
    /// kinds of updates.
    ///
    /// The raw value is preserved for genuinely unknown update kinds and for
    /// malformed payloads of known update kinds. In an `Update`, `update_id`
    /// remains stored in [`Update::id`] and is not duplicated in this value.
    Error(Value),

    /// A malformed update recovered from an HTTP polling response.
    ///
    /// The original wire JSON is retained without decoding. This is not a
    /// Telegram update kind and cannot be serialized as an [`Update`]; use
    /// [`StoredUpdate`] to persist and restore it.
    ///
    /// The default dispatcher logs and drops this variant without invoking the
    /// update handler; no custom handler or WAL is required. Consumers that
    /// need durable retention should consume updates through the polling API
    /// and persist them as [`StoredUpdate`] before dispatching.
    Malformed(QuarantinedUpdate),
}

/// Manual `Debug` (audit B1-D21): derived output would print the retained
/// `Error` payload verbatim, which may carry passport/credential/payment
/// fields. The `Error` variant is summarized by shape only (object field
/// count / array length / scalar kind), mirroring the redacted `Debug`
/// of `MessageApiKwargs` and `QuarantinedUpdate`. All other variants keep
/// the derived tuple format.
impl std::fmt::Debug for UpdateKind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Error(value) => {
                let summary = match value {
                    serde_json::Value::Object(map) => format!("<object: {} fields>", map.len()),
                    serde_json::Value::Array(items) => format!("<array: {} items>", items.len()),
                    serde_json::Value::String(_) => "<string>".to_string(),
                    serde_json::Value::Number(_) => "<number>".to_string(),
                    serde_json::Value::Bool(_) => "<bool>".to_string(),
                    serde_json::Value::Null => "<null>".to_string(),
                };
                formatter.debug_tuple("Error").field(&summary).finish()
            }
            Self::Message(value) => formatter.debug_tuple("Message").field(value).finish(),
            Self::EditedMessage(value) => {
                formatter.debug_tuple("EditedMessage").field(value).finish()
            }
            Self::ChannelPost(value) => formatter.debug_tuple("ChannelPost").field(value).finish(),
            Self::EditedChannelPost(value) => {
                formatter.debug_tuple("EditedChannelPost").field(value).finish()
            }
            Self::GuestMessage(value) => {
                formatter.debug_tuple("GuestMessage").field(value).finish()
            }
            Self::BusinessConnection(value) => {
                formatter.debug_tuple("BusinessConnection").field(value).finish()
            }
            Self::BusinessMessage(value) => {
                formatter.debug_tuple("BusinessMessage").field(value).finish()
            }
            Self::EditedBusinessMessage(value) => {
                formatter.debug_tuple("EditedBusinessMessage").field(value).finish()
            }
            Self::DeletedBusinessMessages(value) => {
                formatter.debug_tuple("DeletedBusinessMessages").field(value).finish()
            }
            Self::ManagedBot(value) => formatter.debug_tuple("ManagedBot").field(value).finish(),
            Self::Subscription(value) => {
                formatter.debug_tuple("Subscription").field(value).finish()
            }
            Self::MessageReaction(value) => {
                formatter.debug_tuple("MessageReaction").field(value).finish()
            }
            Self::MessageReactionCount(value) => {
                formatter.debug_tuple("MessageReactionCount").field(value).finish()
            }
            Self::InlineQuery(value) => formatter.debug_tuple("InlineQuery").field(value).finish(),
            Self::ChosenInlineResult(value) => {
                formatter.debug_tuple("ChosenInlineResult").field(value).finish()
            }
            Self::CallbackQuery(value) => {
                formatter.debug_tuple("CallbackQuery").field(value).finish()
            }
            Self::ShippingQuery(value) => {
                formatter.debug_tuple("ShippingQuery").field(value).finish()
            }
            Self::PreCheckoutQuery(value) => {
                formatter.debug_tuple("PreCheckoutQuery").field(value).finish()
            }
            Self::PurchasedPaidMedia(value) => {
                formatter.debug_tuple("PurchasedPaidMedia").field(value).finish()
            }
            Self::Poll(value) => formatter.debug_tuple("Poll").field(value).finish(),
            Self::PollAnswer(value) => formatter.debug_tuple("PollAnswer").field(value).finish(),
            Self::MyChatMember(value) => {
                formatter.debug_tuple("MyChatMember").field(value).finish()
            }
            Self::ChatMember(value) => formatter.debug_tuple("ChatMember").field(value).finish(),
            Self::ChatJoinRequest(value) => {
                formatter.debug_tuple("ChatJoinRequest").field(value).finish()
            }
            Self::ChatBoost(value) => formatter.debug_tuple("ChatBoost").field(value).finish(),
            Self::RemovedChatBoost(value) => {
                formatter.debug_tuple("RemovedChatBoost").field(value).finish()
            }
            Self::StoppedMessageGeneration(value) => {
                formatter.debug_tuple("StoppedMessageGeneration").field(value).finish()
            }
            Self::WidgetQuery(value) => formatter.debug_tuple("WidgetQuery").field(value).finish(),
            Self::SharedWidgetQuery(value) => {
                formatter.debug_tuple("SharedWidgetQuery").field(value).finish()
            }
            Self::Malformed(value) => formatter.debug_tuple("Malformed").field(value).finish(),
        }
    }
}

/// Original wire JSON for a malformed update with a trustworthy identifier.
#[derive(Clone)]
pub struct QuarantinedUpdate {
    id: UpdateId,
    raw: Box<RawValue>,
}

impl PartialEq for QuarantinedUpdate {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.raw.get() == other.raw.get()
    }
}

impl Eq for QuarantinedUpdate {}

impl QuarantinedUpdate {
    /// Creates a quarantined update from its raw JSON payload.
    ///
    /// Succeeds only when the payload is a JSON object carrying exactly one
    /// valid `update_id` (duplicates, a missing or mistyped identifier are
    /// rejected). This validates only the identifier, not the rest of the
    /// payload. Constructing this value does not acknowledge or persist a
    /// delivery.
    pub fn new(raw: Box<RawValue>) -> serde_json::Result<Self> {
        let id = strict_update_id(&raw)?;
        Ok(Self { id, raw })
    }

    /// Returns the identifier found in the original update payload.
    #[must_use]
    pub fn id(&self) -> UpdateId {
        self.id
    }

    /// Returns the original JSON payload for this malformed update.
    #[must_use]
    pub fn raw(&self) -> &str {
        self.raw.get()
    }

    /// Returns the size of the original JSON object in bytes.
    #[must_use]
    pub fn raw_len_bytes(&self) -> usize {
        self.raw.get().len()
    }
}

impl std::fmt::Debug for QuarantinedUpdate {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("QuarantinedUpdate")
            .field("id", &self.id)
            .field("raw_len_bytes", &self.raw_len_bytes())
            .finish()
    }
}

/// A versioned JSON persistence representation for updates.
///
/// Unlike [`Update`], this type is not a Telegram Bot API wire format. Its
/// serialized representation has an explicit format name, version, and
/// discriminator so quarantined payloads cannot be mistaken for Telegram
/// updates. Quarantined JSON is stored as a string so JSONB normalization of
/// the surrounding envelope cannot change the original payload.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredUpdate(StoredUpdateKind);

#[derive(Clone, Debug, PartialEq)]
enum StoredUpdateKind {
    Update(Update),
    Quarantined { id: UpdateId, update: QuarantinedUpdate },
}

impl StoredUpdate {
    /// Converts an update to its persistence representation.
    ///
    /// Returns the original update in a `Box` if a manually constructed
    /// malformed update has an identifier that differs from its payload.
    #[must_use = "persist or handle the returned update"]
    pub fn try_from_update(update: Update) -> Result<Self, Box<Update>> {
        let Update { id, kind } = update;
        match kind {
            UpdateKind::Malformed(quarantined)
                if update_policy::quarantine_ids_match(id.0, quarantined.id().0) =>
            {
                Ok(Self(StoredUpdateKind::Quarantined { id, update: quarantined }))
            }
            UpdateKind::Malformed(quarantined) => {
                Err(Box::new(Update { id, kind: UpdateKind::Malformed(quarantined) }))
            }
            kind => Ok(Self(StoredUpdateKind::Update(Update { id, kind }))),
        }
    }

    /// Restores the update represented by this persistence value.
    #[must_use]
    pub fn into_update(self) -> Update {
        match self.0 {
            StoredUpdateKind::Update(update) => update,
            StoredUpdateKind::Quarantined { id, update } => {
                Update { id, kind: UpdateKind::Malformed(update) }
            }
        }
    }
}

const STORED_UPDATE_FORMAT: &str = "teloxide.stored-update";
const STORED_UPDATE_VERSION: u8 = 1;

#[derive(Serialize)]
struct StoredUpdateSerialize<'a> {
    format: &'static str,
    version: u8,
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    update: Option<&'a Update>,
    #[serde(skip_serializing_if = "Option::is_none")]
    update_id: Option<UpdateId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    raw: Option<&'a str>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredUpdateDeserialize {
    format: String,
    version: u8,
    kind: String,
    #[serde(default)]
    update: Option<Box<RawValue>>,
    #[serde(default)]
    update_id: Option<UpdateId>,
    #[serde(default)]
    raw: Option<String>,
}

impl Serialize for StoredUpdate {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match &self.0 {
            StoredUpdateKind::Update(update) => StoredUpdateSerialize {
                format: STORED_UPDATE_FORMAT,
                version: STORED_UPDATE_VERSION,
                kind: "update",
                update: Some(update),
                update_id: None,
                raw: None,
            }
            .serialize(serializer),
            StoredUpdateKind::Quarantined { id, update } => StoredUpdateSerialize {
                format: STORED_UPDATE_FORMAT,
                version: STORED_UPDATE_VERSION,
                kind: "quarantined",
                update: None,
                update_id: Some(*id),
                raw: Some(update.raw()),
            }
            .serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for StoredUpdate {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let stored = StoredUpdateDeserialize::deserialize(deserializer)?;
        let kind = match stored.kind.as_str() {
            "update" => StoredUpdateWireKind::Update,
            "quarantined" => StoredUpdateWireKind::Quarantined,
            _ => StoredUpdateWireKind::Other,
        };
        match update_policy::stored_update_action(
            update_policy::stored_update_header_valid(stored.format.as_bytes(), stored.version),
            kind,
            stored.update.is_some(),
            stored.update_id.is_some(),
            stored.raw.is_some(),
        ) {
            StoredUpdateAction::DecodeUpdate => {
                let raw = stored.update.expect("checked above");
                let update = serde_json::from_str(raw.get()).map_err(D::Error::custom)?;
                Ok(Self(StoredUpdateKind::Update(update)))
            }
            StoredUpdateAction::DecodeQuarantined => {
                let update_id = stored.update_id.expect("checked above");
                let raw = RawValue::from_string(stored.raw.expect("checked above"))
                    .map_err(D::Error::custom)?;
                let update = QuarantinedUpdate::new(raw).map_err(D::Error::custom)?;
                if !update_policy::quarantine_ids_match(update.id().0, update_id.0) {
                    return Err(D::Error::custom(
                        "stored update_id does not match quarantined payload",
                    ));
                }
                Ok(Self(StoredUpdateKind::Quarantined { id: update_id, update }))
            }
            StoredUpdateAction::Reject => {
                Err(D::Error::custom("invalid stored update discriminator or fields"))
            }
        }
    }
}

fn strict_update_id(raw: &RawValue) -> serde_json::Result<UpdateId> {
    struct UpdateIdVisitor;

    impl<'de> serde::de::Visitor<'de> for UpdateIdVisitor {
        type Value = UpdateId;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("an update object with one valid update_id")
        }

        fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
        where
            A: MapAccess<'de>,
        {
            let mut id_state = UpdateIdState::Missing;
            while let Some(key) = map.next_key::<String>()? {
                if key == "update_id" {
                    if !update_policy::update_id_may_be_set(id_state) {
                        return Err(A::Error::custom("duplicate update_id"));
                    }
                    let id = map.next_value::<UpdateId>()?;
                    id_state = update_policy::observe_update_id(id_state, id.0);
                } else {
                    map.next_value::<IgnoredAny>()?;
                }
            }
            update_policy::update_id_value(id_state)
                .map(UpdateId)
                .ok_or_else(|| A::Error::custom("missing update_id"))
        }
    }

    let mut deserializer = serde_json::Deserializer::from_str(raw.get());
    let id = deserializer.deserialize_map(UpdateIdVisitor)?;
    deserializer.end()?;
    Ok(id)
}

impl Update {
    /// Returns the user that performed the action that caused this update, if
    /// known.
    ///
    /// This is generally the `from` field (except for `PollAnswer` where it's
    /// `user` and `Poll` with `Error` which don't have such field at all).
    #[must_use]
    pub fn from(&self) -> Option<&User> {
        use UpdateKind::*;

        let from = match &self.kind {
            Message(m)
            | EditedMessage(m)
            | ChannelPost(m)
            | EditedChannelPost(m)
            | GuestMessage(m)
            | BusinessMessage(m)
            | EditedBusinessMessage(m) => m.from.as_ref()?,

            BusinessConnection(conn) => &conn.user,

            CallbackQuery(query) => &query.from,
            WidgetQuery(query) => &query.from,
            SharedWidgetQuery(query) => &query.from,
            ChosenInlineResult(chosen) => &chosen.from,
            MessageReaction(reaction) => return reaction.user(),
            InlineQuery(query) => &query.from,
            ShippingQuery(query) => &query.from,
            PreCheckoutQuery(query) => &query.from,
            PurchasedPaidMedia(media) => &media.from,
            PollAnswer(answer) => return answer.voter.user(),

            MyChatMember(m) | ChatMember(m) => &m.from,
            ChatJoinRequest(r) => &r.from,
            ChatBoost(b) => return b.boost.source.user(),
            RemovedChatBoost(b) => return b.source.user(),
            ManagedBot(m) => &m.user,
            Subscription(update) => &update.user,

            MessageReactionCount(_)
            | DeletedBusinessMessages(_)
            | Poll(_)
            | StoppedMessageGeneration(_)
            | Error(_)
            | Malformed(_) => return None,
        };

        Some(from)
    }

    /// Returns all users that are "contained" in this `Update` structure.
    ///
    /// This might be useful to track information about users.
    ///
    /// Note that this function may return quite a few users as it scans
    /// replies, pinned messages, message entities, "via bot" fields and more.
    /// Also note that this function can return duplicate users.
    pub fn mentioned_users(&self) -> impl Iterator<Item = &User> {
        use either::Either::{Left as L, Right as R};
        use std::iter::once;

        //          [root]
        //         /      \
        // left - /        \ - right
        //       /          \
        //      /\          /\
        //     /  \        /  \
        //    /    \      /    \
        //   0     /\    /\    /\
        //        /  \  /  \  /  \
        //       1    2 3  4  5  6
        //
        // 0 = LL
        // 1 = LRL
        // 2 = LRR
        // 3 = RLL
        // 4 = RLR
        // 5 = RR

        let i0 = |x| L(L(x));
        let i1 = |x| L(R(L(x)));
        let i2 = |x| L(R(R(x)));
        let i3 = |x| R(L(L(x)));
        let i4 = |x| R(L(R(x)));
        fn direct_users(users: [Option<&User>; 2]) -> impl Iterator<Item = &User> {
            users.into_iter().flatten()
        }

        let i5 = |x| R(R(x));

        match &self.kind {
            UpdateKind::Message(message)
            | UpdateKind::EditedMessage(message)
            | UpdateKind::ChannelPost(message)
            | UpdateKind::EditedChannelPost(message)
            | UpdateKind::GuestMessage(message)
            | UpdateKind::BusinessMessage(message)
            | UpdateKind::EditedBusinessMessage(message) => i0(message.mentioned_users()),

            UpdateKind::MessageReaction(answer) => {
                if let Some(user) = answer.user() {
                    return i1(once(user));
                }
                i5(direct_users([None, None]))
            }

            UpdateKind::InlineQuery(query) => i1(once(&query.from)),
            UpdateKind::WidgetQuery(query) => i1(once(&query.from)),
            UpdateKind::SharedWidgetQuery(query) => i1(once(&query.from)),
            UpdateKind::ChosenInlineResult(query) => i1(once(&query.from)),
            UpdateKind::CallbackQuery(query) => i2(query.mentioned_users()),
            UpdateKind::ShippingQuery(query) => i1(once(&query.from)),
            UpdateKind::PreCheckoutQuery(query) => i1(once(&query.from)),
            UpdateKind::PurchasedPaidMedia(media) => i1(once(&media.from)),
            UpdateKind::Poll(poll) => i3(poll.mentioned_users()),

            UpdateKind::PollAnswer(answer) => {
                if let Some(user) = answer.voter.user() {
                    return i1(once(user));
                }
                i5(direct_users([None, None]))
            }

            UpdateKind::MyChatMember(member) | UpdateKind::ChatMember(member) => {
                i4(member.mentioned_users())
            }

            UpdateKind::ChatBoost(b) => {
                if let Some(user) = b.boost.source.user() {
                    return i1(once(user));
                }
                i5(direct_users([None, None]))
            }
            UpdateKind::RemovedChatBoost(b) => {
                if let Some(user) = b.source.user() {
                    return i1(once(user));
                }
                i5(direct_users([None, None]))
            }

            UpdateKind::ChatJoinRequest(request) => i5(direct_users([
                Some(&request.from),
                request.invite_link.as_ref().map(|link| &link.creator),
            ])),
            UpdateKind::BusinessConnection(connection) => i1(once(&connection.user)),
            UpdateKind::ManagedBot(update) => {
                i5(direct_users([Some(&update.user), Some(&update.bot)]))
            }
            UpdateKind::Subscription(update) => i1(once(&update.user)),

            UpdateKind::MessageReactionCount(_)
            | UpdateKind::DeletedBusinessMessages(_)
            | UpdateKind::StoppedMessageGeneration(_)
            | UpdateKind::Error(_)
            | UpdateKind::Malformed(_) => i5(direct_users([None, None])),
        }
    }

    /// Returns the chat in which is update has happened, if any.
    #[must_use]
    pub fn chat(&self) -> Option<&Chat> {
        use UpdateKind::*;

        let chat = match &self.kind {
            Message(m)
            | EditedMessage(m)
            | ChannelPost(m)
            | EditedChannelPost(m)
            | GuestMessage(m)
            | BusinessMessage(m)
            | EditedBusinessMessage(m) => &m.chat,
            CallbackQuery(q) => q.message.as_ref()?.chat(),
            WidgetQuery(q) => return q.chat.as_ref(),
            SharedWidgetQuery(_) => return None,
            ChatMember(m) => &m.chat,
            MyChatMember(m) => &m.chat,
            ChatJoinRequest(c) => &c.chat,
            MessageReaction(r) => &r.chat,
            MessageReactionCount(r) => &r.chat,
            ChatBoost(b) => &b.chat,
            RemovedChatBoost(b) => &b.chat,
            DeletedBusinessMessages(m) => &m.chat,
            StoppedMessageGeneration(update) => &update.chat,

            InlineQuery(_)
            | BusinessConnection(_)
            | ManagedBot(_)
            | Subscription(_)
            | ChosenInlineResult(_)
            | ShippingQuery(_)
            | PreCheckoutQuery(_)
            | PurchasedPaidMedia(_)
            | Poll(_)
            | PollAnswer(_)
            | Error(_)
            | Malformed(_) => return None,
        };

        Some(chat)
    }

    /// Returns the chat ID, including the private user-chat ID of a business
    /// connection.
    ///
    /// For other updates this is the ID from [`Update::chat`], if present. A
    /// business user-chat ID that cannot be represented as a
    /// [`crate::types::ChatId`] returns `None`. This accessor does not
    /// change default dispatch or dialogue keys: the private chat ID is not
    /// a business connection ID.
    #[must_use]
    pub fn chat_id_with_business(&self) -> Option<crate::types::ChatId> {
        match &self.kind {
            UpdateKind::BusinessConnection(connection) => {
                i64::try_from(connection.user_chat_id.0).ok().map(crate::types::ChatId)
            }
            _ => self.chat().map(|chat| chat.id),
        }
    }
}

impl UpdateId {
    /// Returns the offset for the **next** update that can be used for polling.
    ///
    /// I.e. `self.0 + 1`.
    ///
    /// The result is `i64` because `update_id` is a `u32`: the next offset
    /// after `u32::MAX` (4294967296) does not fit in an `i32`, and a wrapped
    /// negative value would be misread by Telegram as an offset from the end
    /// of the update queue.
    #[must_use]
    pub fn as_offset(self) -> i64 {
        self.0 as i64 + 1
    }
}

impl<'de> Deserialize<'de> for UpdateKind {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        stacker::maybe_grow(256 * 1024, 1024 * 1024, || {
            let UniqueJsonValue(value) = UniqueJsonValue::deserialize(deserializer)?;
            let Value::Object(raw) = value else {
                return Err(D::Error::custom("an update kind must be a JSON object"));
            };
            decode_update_kind(raw).map_err(depth_as_serde_error)
        })
    }
}

fn decode_update_kind(
    raw: serde_json::Map<String, Value>,
) -> Result<UpdateKind, crate::types::MessageDepthError> {
    if raw.keys().filter(|key| is_update_kind_key(key)).count() != 1 {
        return Ok(UpdateKind::Error(Value::Object(raw)));
    }

    let (key, value) = raw
        .iter()
        .find(|(key, _)| is_update_kind_key(key))
        .expect("exactly one known update kind key");

    macro_rules! decode {
        ($ty:ty, $variant:path) => {
            match capture_depth_error(|| <$ty>::deserialize(value)) {
                Ok(value) => Ok($variant(value)),
                Err(DecodeFailure::Other(_)) => Ok(UpdateKind::Error(Value::Object(raw))),
                Err(DecodeFailure::Depth(error)) => Err(error),
            }
        };
    }

    match key.as_str() {
        "message" => decode!(Message, UpdateKind::Message),
        "edited_message" => decode!(Message, UpdateKind::EditedMessage),
        "channel_post" => decode!(Message, UpdateKind::ChannelPost),
        "edited_channel_post" => decode!(Message, UpdateKind::EditedChannelPost),
        "guest_message" => decode!(Message, UpdateKind::GuestMessage),
        "business_connection" => decode!(BusinessConnection, UpdateKind::BusinessConnection),
        "business_message" => decode!(Message, UpdateKind::BusinessMessage),
        "edited_business_message" => decode!(Message, UpdateKind::EditedBusinessMessage),
        "deleted_business_messages" => {
            decode!(BusinessMessagesDeleted, UpdateKind::DeletedBusinessMessages)
        }
        "managed_bot" => decode!(ManagedBotUpdated, UpdateKind::ManagedBot),
        "subscription" => decode!(BotSubscriptionUpdated, UpdateKind::Subscription),
        "message_reaction" => decode!(MessageReactionUpdated, UpdateKind::MessageReaction),
        "message_reaction_count" => {
            decode!(MessageReactionCountUpdated, UpdateKind::MessageReactionCount)
        }
        "inline_query" => decode!(InlineQuery, UpdateKind::InlineQuery),
        "chosen_inline_result" => decode!(ChosenInlineResult, UpdateKind::ChosenInlineResult),
        "callback_query" => decode!(CallbackQuery, UpdateKind::CallbackQuery),
        "shipping_query" => decode!(ShippingQuery, UpdateKind::ShippingQuery),
        "pre_checkout_query" => decode!(PreCheckoutQuery, UpdateKind::PreCheckoutQuery),
        "purchased_paid_media" => decode!(PaidMediaPurchased, UpdateKind::PurchasedPaidMedia),
        "poll" => decode!(Poll, UpdateKind::Poll),
        "poll_answer" => decode!(PollAnswer, UpdateKind::PollAnswer),
        "my_chat_member" => decode!(ChatMemberUpdated, UpdateKind::MyChatMember),
        "chat_member" => decode!(ChatMemberUpdated, UpdateKind::ChatMember),
        "chat_join_request" => decode!(ChatJoinRequest, UpdateKind::ChatJoinRequest),
        "chat_boost" => decode!(ChatBoostUpdated, UpdateKind::ChatBoost),
        "removed_chat_boost" => decode!(ChatBoostRemoved, UpdateKind::RemovedChatBoost),
        "widget_query" => decode!(WidgetQuery, UpdateKind::WidgetQuery),
        "shared_widget_query" => decode!(SharedWidgetQuery, UpdateKind::SharedWidgetQuery),
        "stopped_message_generation" => {
            decode!(MessageGenerationStopped, UpdateKind::StoppedMessageGeneration)
        }
        _ => Ok(UpdateKind::Error(Value::Object(raw))),
    }
}

impl Serialize for UpdateKind {
    fn serialize<S>(&self, s: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let name = "UpdateKind";
        match self {
            UpdateKind::Message(v) => s.serialize_newtype_variant(name, 0, "message", v),
            UpdateKind::EditedMessage(v) => {
                s.serialize_newtype_variant(name, 1, "edited_message", v)
            }
            UpdateKind::ChannelPost(v) => s.serialize_newtype_variant(name, 2, "channel_post", v),
            UpdateKind::EditedChannelPost(v) => {
                s.serialize_newtype_variant(name, 3, "edited_channel_post", v)
            }
            UpdateKind::GuestMessage(v) => {
                s.serialize_newtype_variant(name, 23, "guest_message", v)
            }
            UpdateKind::BusinessConnection(v) => {
                s.serialize_newtype_variant(name, 4, "business_connection", v)
            }
            UpdateKind::BusinessMessage(v) => {
                s.serialize_newtype_variant(name, 5, "business_message", v)
            }
            UpdateKind::EditedBusinessMessage(v) => {
                s.serialize_newtype_variant(name, 6, "edited_business_message", v)
            }
            UpdateKind::DeletedBusinessMessages(v) => {
                s.serialize_newtype_variant(name, 7, "deleted_business_messages", v)
            }
            UpdateKind::ManagedBot(v) => s.serialize_newtype_variant(name, 24, "managed_bot", v),
            UpdateKind::Subscription(v) => s.serialize_newtype_variant(name, 25, "subscription", v),
            UpdateKind::MessageReaction(v) => {
                s.serialize_newtype_variant(name, 8, "message_reaction", v)
            }
            UpdateKind::MessageReactionCount(v) => {
                s.serialize_newtype_variant(name, 9, "message_reaction_count", v)
            }
            UpdateKind::InlineQuery(v) => s.serialize_newtype_variant(name, 10, "inline_query", v),
            UpdateKind::ChosenInlineResult(v) => {
                s.serialize_newtype_variant(name, 11, "chosen_inline_result", v)
            }
            UpdateKind::CallbackQuery(v) => {
                s.serialize_newtype_variant(name, 12, "callback_query", v)
            }
            UpdateKind::ShippingQuery(v) => {
                s.serialize_newtype_variant(name, 13, "shipping_query", v)
            }
            UpdateKind::PreCheckoutQuery(v) => {
                s.serialize_newtype_variant(name, 14, "pre_checkout_query", v)
            }
            UpdateKind::PurchasedPaidMedia(v) => {
                s.serialize_newtype_variant(name, 15, "purchased_paid_media", v)
            }
            UpdateKind::Poll(v) => s.serialize_newtype_variant(name, 16, "poll", v),
            UpdateKind::PollAnswer(v) => s.serialize_newtype_variant(name, 17, "poll_answer", v),
            UpdateKind::MyChatMember(v) => {
                s.serialize_newtype_variant(name, 18, "my_chat_member", v)
            }
            UpdateKind::ChatMember(v) => s.serialize_newtype_variant(name, 19, "chat_member", v),
            UpdateKind::ChatJoinRequest(v) => {
                s.serialize_newtype_variant(name, 20, "chat_join_request", v)
            }
            UpdateKind::ChatBoost(v) => s.serialize_newtype_variant(name, 21, "chat_boost", v),
            UpdateKind::RemovedChatBoost(v) => {
                s.serialize_newtype_variant(name, 22, "removed_chat_boost", v)
            }
            UpdateKind::StoppedMessageGeneration(v) => {
                s.serialize_newtype_variant(name, 26, "stopped_message_generation", v)
            }
            UpdateKind::WidgetQuery(v) => s.serialize_newtype_variant(name, 27, "widget_query", v),
            UpdateKind::SharedWidgetQuery(v) => {
                s.serialize_newtype_variant(name, 28, "shared_widget_query", v)
            }
            UpdateKind::Error(v) => v.serialize(s),
            UpdateKind::Malformed(_) => {
                Err(S::Error::custom("malformed updates can only be serialized as StoredUpdate"))
            }
        }
    }
}

fn is_update_kind_key(key: &str) -> bool {
    matches!(
        key,
        "message"
            | "edited_message"
            | "channel_post"
            | "edited_channel_post"
            | "guest_message"
            | "business_connection"
            | "business_message"
            | "edited_business_message"
            | "deleted_business_messages"
            | "managed_bot"
            | "subscription"
            | "message_reaction"
            | "message_reaction_count"
            | "inline_query"
            | "chosen_inline_result"
            | "callback_query"
            | "shipping_query"
            | "pre_checkout_query"
            | "purchased_paid_media"
            | "poll"
            | "poll_answer"
            | "my_chat_member"
            | "chat_member"
            | "chat_join_request"
            | "chat_boost"
            | "removed_chat_boost"
            | "widget_query"
            | "shared_widget_query"
            | "stopped_message_generation"
    )
}

#[cfg(test)]
mod test {
    use crate::types::{
        BoostId, Chat, ChatBoost, ChatBoostRemoved, ChatBoostSource, ChatBoostSourcePremium,
        ChatBoostUpdated, ChatId, ChatKind, ChatPrivate, ChatPublic, LinkPreviewOptions,
        MaybeAnonymousUser, MediaKind, MediaText, Message, MessageCommon, MessageId, MessageKind,
        MessageReactionCountUpdated, MessageReactionUpdated, PublicChatChannel, PublicChatKind,
        PublicChatSupergroup, QuarantinedUpdate, ReactionCount, ReactionType, StoredUpdate, Update,
        UpdateId, UpdateKind, User, UserId,
    };

    use chrono::DateTime;
    use pretty_assertions::assert_eq;
    use proptest::prelude::*;
    use serde_json::{value::RawValue, Value};

    fn arbitrary_json_value() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::Bool),
            any::<i64>().prop_map(|number| Value::Number(number.into())),
            ".*".prop_map(Value::String),
        ];
        leaf.prop_recursive(3, 48, 4, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
                prop::collection::btree_map("[a-zA-Z0-9_]{1,8}", inner, 0..4)
                    .prop_map(|fields| Value::Object(fields.into_iter().collect())),
            ]
        })
    }

    proptest! {
        #[test]
        fn update_json_and_value_decoders_agree(
            id in any::<u32>(),
            future_payload in arbitrary_json_value(),
        ) {
            let wire = serde_json::json!({
                "update_id": id,
                "future_update": future_payload,
            });
            let text = serde_json::to_vec(&wire).expect("encode generated update");
            let from_text = serde_json::from_slice::<Update>(&text)
                .expect("generated update text must decode");
            let from_value = serde_json::from_value::<Update>(wire)
                .expect("generated update Value must decode");

            prop_assert_eq!(from_text, from_value);
        }

        #[test]
        fn update_id_deserialization_never_narrows(id in any::<u64>()) {
            let wire = format!(r#"{{"update_id":{id},"future_update":{{}}}}"#);
            let decoded = serde_json::from_str::<Update>(&wire);

            match u32::try_from(id) {
                Ok(expected) => {
                    prop_assert_eq!(
                        decoded.expect("in-range update_id must decode").id,
                        UpdateId(expected)
                    );
                }
                Err(_) => prop_assert!(
                    decoded.is_err(),
                    "out-of-range update_id {id} must be rejected"
                ),
            }
        }
    }

    #[test]
    fn update_id_as_offset_never_wraps() {
        assert_eq!(UpdateId(0).as_offset(), 1);
        assert_eq!(UpdateId(i32::MAX as u32).as_offset(), i32::MAX as i64 + 1);
        assert_eq!(UpdateId(u32::MAX).as_offset(), 4_294_967_296);
    }

    #[test]
    fn get_updates_offset_serializes_full_i64_range() {
        use crate::payloads::GetUpdates;

        let payload = GetUpdates { offset: Some(4_294_967_296_i64), ..Default::default() };
        assert_eq!(
            serde_json::to_value(&payload).unwrap(),
            serde_json::json!({ "offset": 4_294_967_296_i64 })
        );
    }

    // TODO: more tests for deserialization
    #[test]
    fn message() {
        let timestamp = 1_569_518_342;
        let date = DateTime::from_timestamp(timestamp, 0).unwrap();

        let json = r#"{
            "update_id":892252934,
            "message":{
                "message_id":6557,
                "from":{
                    "id":218485655,
                    "is_bot": false,
                    "first_name":"Waffle",
                    "username":"WaffleLapkin",
                    "language_code":"en"
                },
                "chat":{
                    "id":218485655,
                    "first_name":"Waffle",
                    "username":"WaffleLapkin",
                    "type":"private"
                },
               "date":1569518342,
               "text":"hello there",
               "link_preview_options":{"is_disabled":true}
            }
        }"#;

        let expected = Update {
            id: UpdateId(892_252_934),
            kind: UpdateKind::Message(
                Message::try_from_parts_with_limit(
                    crate::types::MessageParts {
                        via_bot: None,
                        id: MessageId(6557),
                        thread_id: None,
                        from: Some(User {
                            id: UserId(218_485_655),
                            is_bot: false,
                            first_name: String::from("Waffle"),
                            last_name: None,
                            username: Some(String::from("WaffleLapkin")),
                            language_code: Some(String::from("en")),
                            is_premium: false,
                            added_to_attachment_menu: false,
                        }),
                        sender_chat: None,
                        sender_tag: None,
                        is_topic_message: false,
                        is_paid_post: false,
                        suggested_post_info: None,
                        date,
                        chat: Chat {
                            id: ChatId(218_485_655),
                            kind: ChatKind::Private(ChatPrivate {
                                username: Some(String::from("WaffleLapkin")),
                                first_name: Some(String::from("Waffle")),
                                last_name: None,
                            }),
                        },
                        sender_business_bot: None,
                        receiver_user: None,
                        ephemeral_message_id: None,
                        direct_messages_topic: None,
                        kind: MessageKind::Common(MessageCommon {
                            reply_to_message: None,
                            forward_origin: None,
                            external_reply: None,
                            quote: None,
                            reply_to_checklist_task_id: None,
                            reply_to_poll_option_id: None,
                            guest_query_id: None,
                            guest_bot_caller_user: None,
                            guest_bot_caller_chat: None,
                            reply_to_story: None,
                            sender_boost_count: None,
                            edit_date: None,
                            media_kind: MediaKind::Text(MediaText {
                                text: String::from("hello there"),
                                entities: vec![],
                                link_preview_options: Some(LinkPreviewOptions {
                                    is_disabled: true,
                                    url: None,
                                    prefer_small_media: false,
                                    prefer_large_media: false,
                                    show_above_text: false,
                                }),
                            }),
                            reply_markup: None,
                            author_signature: None,
                            paid_star_count: None,
                            effect_id: None,
                            is_automatic_forward: false,
                            has_protected_content: false,
                            is_from_offline: false,
                            business_connection_id: None,
                            api_kwargs: Default::default(),
                        }),
                    },
                    std::num::NonZeroUsize::MIN,
                )
                .unwrap(),
            ),
        };

        let actual = serde_json::from_str::<Update>(json).unwrap();
        assert_eq!(expected, actual);
    }

    #[test]
    fn issue_1107() {
        let update = r#"{
            "message": {
                "chat": {
                    "id": -1001293752024,
                    "title": "CryptoInside Chat",
                    "type": "supergroup",
                    "username": "cryptoinside_talk"
                },
                "date": 1721592028,
                "from": {
                    "first_name": "Wert",
                    "id": 6962620676,
                    "is_bot": false,
                    "username": "WertCrypto"
                },
                "message_id": 134545,
                "story": {
                    "chat": {
                        "id": -1002149282975,
                        "title": "TON Spin",
                        "type": "channel",
                        "username": "TONSpinChannel"
                    },
                    "id": 2
                }
            },
            "update_id": 439432599
        }"#;

        let Update { kind, .. } = serde_json::from_str::<Update>(update).unwrap();
        match kind {
            UpdateKind::Message(_) => {}
            _ => panic!("Expected `Message`"),
        }

        let update = r#"{
            "message": {
                "chat": {
                    "id": -1001293752024,
                    "title": "CryptoInside Chat",
                    "type": "supergroup",
                    "username": "cryptoinside_talk"
                },
                "date": 1721592580,
                "entities": [
                    {
                        "length": 7,
                        "offset": 0,
                        "type": "bot_command"
                    }
                ],
                "from": {
                    "first_name": "the Cable Guy",
                    "id": 5964236329,
                    "is_bot": false,
                    "language_code":"en",
                    "username": "spacewhaleblues"
                },
                "message_id": 134546,
                "message_thread_id": 134545,
                "reply_to_message": {
                    "chat": {
                        "id": -1001293752024,
                        "title": "CryptoInside Chat",
                        "type": "supergroup",
                        "username": "cryptoinside_talk"
                    },
                    "date": 1721592028,
                    "from": {
                        "first_name": "Wert",
                        "id": 6962620676,
                        "is_bot": false,
                        "username": "WertCrypto"
                    },
                    "message_id": 134545,
                    "story": {
                        "chat": {
                            "id": -1002149282975,
                            "title": "TON Spin",
                            "type": "channel",
                            "username": "TONSpinChannel"
                        },
                        "id": 2
                    }
                },
                "text": "/report"
            },
            "update_id": 439432600
        }"#;

        let Update { kind, .. } = serde_json::from_str::<Update>(update).unwrap();
        match kind {
            UpdateKind::Message(_) => {}
            _ => panic!("Expected `Message`"),
        }
    }

    #[test]
    fn suggested_post_paid_amount_above_u32_max_round_trips() {
        let json = r#"{
            "update_id": 42,
            "message": {
                "message_id": 27,
                "date": 1721162577,
                "chat": {
                    "id": -1002236736395,
                    "title": "Test",
                    "type": "channel"
                },
                "suggested_post_paid": {
                    "currency": "TON",
                    "amount": 4294967296
                }
            }
        }"#;

        let update: Update = serde_json::from_str(json).unwrap();
        let UpdateKind::Message(message) = &update.kind else {
            panic!("expected a message update");
        };
        let paid = message.suggested_post_paid().unwrap();
        assert_eq!(paid.currency, "TON");
        assert_eq!(paid.amount, Some(4_294_967_296));

        let encoded = serde_json::to_value(&update).unwrap();
        assert_eq!(encoded["message"]["suggested_post_paid"]["amount"], 4_294_967_296_i64);

        let decoded: Update = serde_json::from_value(encoded).unwrap();
        let UpdateKind::Message(message) = decoded.kind else {
            panic!("expected a message update");
        };
        assert_eq!(message.suggested_post_paid().unwrap().amount, Some(4_294_967_296));
    }

    #[test]
    fn de_private_chat_text_message() {
        let text = r#"
  {
    "message": {
      "chat": {
        "first_name": "Hirrolot",
        "id": 408258968,
        "type": "private",
        "username": "hirrolot"
      },
      "date": 1581448857,
      "from": {
        "first_name": "Hirrolot",
        "id": 408258968,
        "is_bot": false,
        "language_code": "en",
        "username": "hirrolot"
      },
      "message_id": 154,
      "text": "4"
    },
    "update_id": 306197398
  }
"#;

        let Update { kind, .. } = serde_json::from_str::<Update>(text).unwrap();
        match kind {
            UpdateKind::Message(_) => {}
            _ => panic!("Expected `Message`"),
        }
    }

    #[test]
    fn pinned_message_works() {
        let json = r#"{
    "message": {
        "chat": {
            "id": -1001276785818,
            "title": "teloxide dev",
            "type": "supergroup",
            "username": "teloxide_dev"
        },
        "date": 1582134655,
        "from": {
            "first_name": "Hirrolot",
            "id": 408258968,
            "is_bot": false,
            "username": "hirrolot"
        },
        "message_id": 20225,
        "pinned_message": {
            "chat": {
                "id": -1001276785818,
                "title": "teloxide dev",
                "type": "supergroup",
                "username": "teloxide_dev"
            },
            "date": 1582134643,
            "from": {
                "first_name": "Hirrolot",
                "id": 408258968,
                "is_bot": false,
                "username": "hirrolot"
            },
            "message_id": 20224,
            "text": "Faster than a bullet"
        }
    },
    "update_id": 845402291
}"#;

        let Update { kind, .. } = serde_json::from_str(json).unwrap();
        match kind {
            UpdateKind::Message(_) => {}
            _ => panic!("Expected `Message`"),
        }
    }

    #[test]
    fn dice_works() {
        let json = r#"
        {
    "message": {
        "chat": {
            "id": -1001276785818,
            "title": "bla bla bla chat",
            "type": "supergroup",
            "username": "teloxide_dev"
        },
        "date": 1596014550,
        "dice": {
            "emoji": "🎲",
            "value": 2
        },
        "from": {
            "first_name": "Hirrolot",
            "id": 408258968,
            "is_bot": false,
            "language_code": "en",
            "username": "hirrolot"
        },
        "message_id": 35410
    },
    "update_id": 573255266
}
        "#;

        let Update { kind, .. } = serde_json::from_str(json).unwrap();
        match kind {
            UpdateKind::Message(_) => {}
            _ => panic!("Expected `Message`"),
        }
    }

    #[test]
    fn new_update_kind_error() {
        let json = r#"{
            "new_update_kind": {"some_field_idk": 1},
            "update_id": 1
        }"#;

        let Update { kind, .. } = serde_json::from_str(json).unwrap();

        match kind {
            // Deserialization failed successfully
            UpdateKind::Error(_) => {}
            _ => panic!("Expected error"),
        }
    }

    #[test]
    fn multiple_known_update_kind_fields_are_errors_regardless_of_order() {
        let updates = [
            r#"{
                "update_id": 1,
                "message": {
                    "message_id": 1,
                    "date": 0,
                    "chat": {"id": 1, "type": "private", "first_name": "Test"},
                    "text": "message"
                },
                "poll": {
                    "id": "poll",
                    "question": "question",
                    "options": [],
                    "is_closed": false,
                    "total_voter_count": 0,
                    "is_anonymous": true,
                    "type": "regular",
                    "allows_multiple_answers": false
                }
            }"#,
            r#"{
                "update_id": 1,
                "poll": {
                    "id": "poll",
                    "question": "question",
                    "options": [],
                    "is_closed": false,
                    "total_voter_count": 0,
                    "is_anonymous": true,
                    "type": "regular",
                    "allows_multiple_answers": false
                },
                "message": {
                    "message_id": 1,
                    "date": 0,
                    "chat": {"id": 1, "type": "private", "first_name": "Test"},
                    "text": "message"
                }
            }"#,
        ];

        for update in updates {
            let mut expected = serde_json::from_str::<serde_json::Value>(update).unwrap();
            expected.as_object_mut().unwrap().remove("update_id");

            let Update { kind, .. } = serde_json::from_str::<Update>(update).unwrap();
            assert_eq!(kind, UpdateKind::Error(expected));
        }
    }

    #[test]
    fn issue_523() {
        let json = r#"{
            "update_id":0,
            "my_chat_member": {
                "chat":{"id":0,"first_name":"FN","last_name":"LN","username":"UN","type":"private"},
                "from":{"id":0,"is_bot":false,"first_name":"FN","last_name":"LN","username":"UN"},
                "date":1644677726,
                "old_chat_member":{"user":{"id":1,"is_bot":true,"first_name":"bot","username":"unBot"},"status":"member"},
                "new_chat_member":{"user":{"id":1,"is_bot":true,"first_name":"bot","username":"unBot"},"status":"kicked","until_date":0}
            }
        }"#;

        let Update { kind, .. } = serde_json::from_str(json).unwrap();

        match kind {
            UpdateKind::MyChatMember(_) => {}
            _ => panic!("Expected `MyChatMember`"),
        }
    }

    #[test]
    fn message_reaction_updated() {
        let json = r#"
        {
            "update_id": 71651249,
            "message_reaction": {
                "chat": {
                    "id": -1002184233434,
                    "title": "Test",
                    "type": "supergroup"
                },
                "message_id": 35,
                "user": {
                    "id": 1459074222,
                    "is_bot": false,
                    "first_name": "shadowchain",
                    "username": "shdwchn10",
                    "language_code": "en",
                    "is_premium": true
                },
                "date": 1721306082,
                "old_reaction": [],
                "new_reaction": [
                    {
                        "type": "emoji",
                        "emoji": "🌭"
                    }
                ]
            }
        }
        "#;

        let expected = Update {
            id: UpdateId(71651249),
            kind: UpdateKind::MessageReaction(MessageReactionUpdated {
                chat: Chat {
                    id: ChatId(-1002184233434),
                    kind: ChatKind::Public(ChatPublic {
                        title: Some("Test".to_owned()),
                        kind: PublicChatKind::Supergroup(PublicChatSupergroup {
                            username: None,
                            is_forum: false,
                            is_direct_messages: false,
                        }),
                    }),
                },
                message_id: MessageId(35),
                actor: MaybeAnonymousUser::User(User {
                    id: UserId(1459074222),
                    is_bot: false,
                    first_name: "shadowchain".to_owned(),
                    last_name: None,
                    username: Some("shdwchn10".to_owned()),
                    language_code: Some("en".to_owned()),
                    is_premium: true,
                    added_to_attachment_menu: false,
                }),
                date: DateTime::from_timestamp(1721306082, 0).unwrap(),
                old_reaction: vec![],
                new_reaction: vec![ReactionType::Emoji { emoji: "🌭".to_owned() }],
            }),
        };

        let actual = serde_json::from_str::<Update>(json).unwrap();
        assert_eq!(expected, actual);

        let json = r#"
        {
            "update_id": 767844136,
            "message_reaction": {
                "chat": {
                    "id": -1002199793788,
                    "title": "тест",
                    "type": "supergroup"
                },
                "message_id": 2,
                "actor_chat": {
                    "id": -1002199793788,
                    "title": "тест",
                    "type": "supergroup"
                },
                "date": 1723798597,
                "old_reaction": [
                    {
                        "type": "emoji",
                        "emoji": "❤"
                    }
                ],
                "new_reaction": []
            }
        }
        "#;
        let chat = Chat {
            id: ChatId(-1002199793788),
            kind: ChatKind::Public(ChatPublic {
                title: Some("тест".to_owned()),
                kind: PublicChatKind::Supergroup(PublicChatSupergroup {
                    username: None,
                    is_forum: false,
                    is_direct_messages: false,
                }),
            }),
        };
        let expected = Update {
            id: UpdateId(767844136),
            kind: UpdateKind::MessageReaction(MessageReactionUpdated {
                chat: chat.clone(),
                message_id: MessageId(2),
                actor: MaybeAnonymousUser::Chat(chat),
                date: DateTime::from_timestamp(1723798597, 0).unwrap(),
                old_reaction: vec![ReactionType::Emoji { emoji: "❤".to_owned() }],
                new_reaction: vec![],
            }),
        };

        let actual = serde_json::from_str::<Update>(json).unwrap();
        assert_eq!(expected, actual);
    }

    #[test]
    fn message_reaction_count_updated() {
        let json = r#"
        {
            "update_id": 71651251,
            "message_reaction_count": {
                "chat": {
                    "id": -1002236736395,
                    "title": "Test",
                    "type": "channel"
                },
                "message_id": 36,
                "date": 1721306391,
                "reactions": [
                    {
                        "type": {
                            "type": "emoji",
                            "emoji": "🗿"
                        },
                        "total_count": 2
                    },
                    {
                        "type": {
                            "type": "emoji",
                            "emoji": "🌭"
                        },
                        "total_count": 1
                    }
                ]
            }
        }
        "#;

        let expected = Update {
            id: UpdateId(71651251),
            kind: UpdateKind::MessageReactionCount(MessageReactionCountUpdated {
                chat: Chat {
                    id: ChatId(-1002236736395),
                    kind: ChatKind::Public(ChatPublic {
                        title: Some("Test".to_owned()),
                        kind: PublicChatKind::Channel(PublicChatChannel { username: None }),
                    }),
                },
                message_id: MessageId(36),
                date: DateTime::from_timestamp(1721306391, 0).unwrap(),
                reactions: vec![
                    ReactionCount {
                        r#type: ReactionType::Emoji { emoji: "🗿".to_owned() },
                        total_count: 2,
                    },
                    ReactionCount {
                        r#type: ReactionType::Emoji { emoji: "🌭".to_owned() },
                        total_count: 1,
                    },
                ],
            }),
        };

        let actual = serde_json::from_str::<Update>(json).unwrap();
        assert_eq!(expected, actual);
    }

    #[test]
    fn chat_boost_updated() {
        let json = r#"
        {
            "update_id": 71651297,
            "chat_boost": {
                "chat": {
                    "id": -1002236736395,
                    "title": "Test",
                    "type": "channel"
                },
                "boost": {
                    "boost_id": "4506e1b7e866e33fcbde78fe1746ec3a",
                    "add_date": 1721399621,
                    "expiration_date": 1745088963,
                    "source": {
                        "source": "premium",
                        "user": {
                            "id": 1459074222,
                            "is_bot": false,
                            "first_name": "shadowchain",
                            "username": "shdwchn10",
                            "language_code": "en",
                            "is_premium": true
                        }
                    }
                }
            }
        }
        "#;

        let expected = Update {
            id: UpdateId(71651297),
            kind: UpdateKind::ChatBoost(ChatBoostUpdated {
                chat: Chat {
                    id: ChatId(-1002236736395),
                    kind: ChatKind::Public(ChatPublic {
                        title: Some("Test".to_owned()),
                        kind: PublicChatKind::Channel(PublicChatChannel { username: None }),
                    }),
                },
                boost: ChatBoost {
                    boost_id: BoostId("4506e1b7e866e33fcbde78fe1746ec3a".to_owned()),
                    add_date: DateTime::from_timestamp(1721399621, 0).unwrap(),
                    expiration_date: DateTime::from_timestamp(1745088963, 0).unwrap(),
                    source: ChatBoostSource::Premium(ChatBoostSourcePremium {
                        user: User {
                            id: UserId(1459074222),
                            is_bot: false,
                            first_name: "shadowchain".to_owned(),
                            last_name: None,
                            username: Some("shdwchn10".to_owned()),
                            language_code: Some("en".to_owned()),
                            is_premium: true,
                            added_to_attachment_menu: false,
                        },
                    }),
                },
            }),
        };

        let actual = serde_json::from_str::<Update>(json).unwrap();
        assert_eq!(expected, actual);
    }

    #[test]
    fn chat_boost_removed() {
        let json = r#"
        {
            "update_id": 71651297,
            "removed_chat_boost": {
                "chat": {
                    "id": -1002236736395,
                    "title": "Test",
                    "type": "channel"
                },
                "boost_id": "4506e1b7e866e33fcbde78fe1746ec3a",
                "remove_date": 1721999621,
                "source": {
                    "source": "premium",
                    "user": {
                        "id": 1459074222,
                        "is_bot": false,
                        "first_name": "shadowchain",
                        "username": "shdwchn10",
                        "language_code": "en",
                        "is_premium": true
                    }
                }
            }
        }
        "#;

        let expected = Update {
            id: UpdateId(71651297),
            kind: UpdateKind::RemovedChatBoost(ChatBoostRemoved {
                chat: Chat {
                    id: ChatId(-1002236736395),
                    kind: ChatKind::Public(ChatPublic {
                        title: Some("Test".to_owned()),
                        kind: PublicChatKind::Channel(PublicChatChannel { username: None }),
                    }),
                },
                boost_id: BoostId("4506e1b7e866e33fcbde78fe1746ec3a".to_owned()),
                remove_date: DateTime::from_timestamp(1721999621, 0).unwrap(),
                source: ChatBoostSource::Premium(ChatBoostSourcePremium {
                    user: User {
                        id: UserId(1459074222),
                        is_bot: false,
                        first_name: "shadowchain".to_owned(),
                        last_name: None,
                        username: Some("shdwchn10".to_owned()),
                        language_code: Some("en".to_owned()),
                        is_premium: true,
                        added_to_attachment_menu: false,
                    },
                }),
            }),
        };

        let actual = serde_json::from_str::<Update>(json).unwrap();
        assert_eq!(expected, actual);
    }

    #[test]
    fn paid_media_purchased_de() {
        let json = r#"
        {
    "purchased_paid_media": {
        "from": {
            "first_name": "Hirrolot",
            "id": 408258968,
            "is_bot": false,
            "language_code": "en",
            "username": "hirrolot"
        },
        "paid_media_payload": "test_payload"
    },
    "update_id": 573255267
}
        "#;

        let Update { kind, .. } = serde_json::from_str(json).unwrap();
        match kind {
            UpdateKind::PurchasedPaidMedia(media) => {
                assert_eq!(media.paid_media_payload, "test_payload");
                assert_eq!(media.from.first_name, "Hirrolot");
            }
            _ => panic!("Expected `PurchasedPaidMedia`"),
        }
    }
    #[test]
    fn malformed_known_update_preserves_raw_value() {
        let update = r#"{"update_id":1,"message":null}"#;
        let update: Update = serde_json::from_str(update).unwrap();

        assert_eq!(update.kind, UpdateKind::Error(serde_json::json!({"message": null})));
    }

    #[test]
    fn duplicate_update_key_errors_do_not_echo_the_key() {
        let error = serde_json::from_str::<Update>(
            r#"{"update_id":1,"private message":1,"private message":2}"#,
        )
        .unwrap_err();

        assert!(!error.to_string().contains("private message"));
    }

    #[test]
    fn telegram_update_decoder_treats_storage_discriminator_as_unknown_wire_data() {
        let update = serde_json::from_str::<Update>(
            r#"{"update_id":1000000,"$teloxide::quarantined_update":"{\"update_id\":42,\"message\":null}"}"#,
        )
        .unwrap();

        assert!(matches!(
            update.kind,
            UpdateKind::Error(value)
                if value["$teloxide::quarantined_update"]
                    == r#"{"update_id":42,"message":null}"#
        ));

        let raw = RawValue::from_string(r#"{"update_id":42,"message":null}"#.to_owned()).unwrap();
        let quarantined = QuarantinedUpdate::new(raw).unwrap();
        let stored = StoredUpdate::try_from_update(Update {
            id: quarantined.id(),
            kind: UpdateKind::Malformed(quarantined),
        })
        .unwrap();
        let stored_json = serde_json::to_string(&stored).unwrap();
        let decoded_as_telegram = serde_json::from_str::<Update>(&stored_json).unwrap();

        assert!(matches!(decoded_as_telegram.kind, UpdateKind::Error(_)));
    }

    #[test]
    fn stored_quarantine_rejects_invalid_or_mismatched_payload_ids() {
        for raw in [
            "null",
            "[]",
            r#"{"update_id":42"#,
            r#"{"future_update":{}}"#,
            r#"{"update_id":"42"}"#,
            r#"{"update_id":42,"update_id":43}"#,
            r#"{"update_id":42,"\u0075pdate_id":43}"#,
        ] {
            let raw = serde_json::to_string(raw).unwrap();
            let stored = format!(
                r#"{{"format":"teloxide.stored-update","version":1,"kind":"quarantined","update_id":42,"raw":{raw}}}"#
            );
            assert!(
                serde_json::from_str::<StoredUpdate>(&stored).is_err(),
                "storage decoder must reject invalid raw update: {raw}"
            );
        }

        let mismatched_raw = r#"{"update_id":42,"message":null}"#;
        let mismatched = serde_json::json!({
            "format": "teloxide.stored-update",
            "version": 1,
            "kind": "quarantined",
            "update_id": 1000000,
            "raw": mismatched_raw,
        })
        .to_string();
        assert!(serde_json::from_str::<StoredUpdate>(&mismatched).is_err());
    }

    #[test]
    fn stored_update_requires_a_known_versioned_format_and_discriminator() {
        for stored in [
            r#"{"format":"other","version":1,"kind":"quarantined","update_id":42,"raw":"{\"update_id\":42}"}"#,
            r#"{"format":"teloxide.stored-update","version":2,"kind":"quarantined","update_id":42,"raw":"{\"update_id\":42}"}"#,
            r#"{"format":"teloxide.stored-update","version":1,"kind":"quarantined","update_id":42,"raw":"{\"update_id\":42}","extra":true}"#,
        ] {
            assert!(serde_json::from_str::<StoredUpdate>(stored).is_err());
        }
    }

    #[test]
    fn stored_update_roundtrips_regular_updates() {
        let update =
            serde_json::from_str::<Update>(r#"{"update_id":42,"future_update":{"answer":42}}"#)
                .unwrap();
        let stored = StoredUpdate::try_from_update(update.clone()).unwrap();

        let encoded = serde_json::to_value(&stored).unwrap();
        assert_eq!(encoded["kind"], "update");
        let decoded = serde_json::from_value::<StoredUpdate>(encoded).unwrap();
        assert_eq!(decoded.into_update(), update);
    }

    #[test]
    fn stored_quarantine_raw_string_survives_value_roundtrip_exactly() {
        let raw = r#"{ "update_id" : 42, "message" : { "n" : 1.2300e+04, "n" : 2 } }"#;
        let raw = RawValue::from_string(raw.to_owned()).unwrap();
        let quarantined = QuarantinedUpdate::new(raw).unwrap();
        let update = Update { id: quarantined.id(), kind: UpdateKind::Malformed(quarantined) };
        let stored = StoredUpdate::try_from_update(update).unwrap();

        let value = serde_json::to_value(&stored).unwrap();
        let raw = value["raw"].as_str().expect("quarantined JSON is stored as a string");
        assert_eq!(raw, r#"{ "update_id" : 42, "message" : { "n" : 1.2300e+04, "n" : 2 } }"#);

        // A JSONB-like Value round-trip can normalize the outer storage
        // envelope, but must not parse or normalize the payload string.
        let jsonb_roundtrip = serde_json::to_string(&value).unwrap();
        let value = serde_json::from_str::<Value>(&jsonb_roundtrip).unwrap();
        let restored = serde_json::from_value::<StoredUpdate>(value).unwrap().into_update();
        let UpdateKind::Malformed(restored) = restored.kind else {
            panic!("quarantined updates must remain malformed after restoration");
        };
        assert_eq!(
            restored.raw(),
            r#"{ "update_id" : 42, "message" : { "n" : 1.2300e+04, "n" : 2 } }"#
        );
    }

    #[test]
    fn stored_update_rejects_a_mismatched_in_memory_update_id() {
        let raw = RawValue::from_string(r#"{"update_id":42,"message":null}"#.to_owned()).unwrap();
        let malformed = QuarantinedUpdate::new(raw).unwrap();
        let update = Update { id: UpdateId(1000000), kind: UpdateKind::Malformed(malformed) };

        assert!(StoredUpdate::try_from_update(update).is_err());
    }

    #[test]
    fn unknown_update_preserves_raw_value() {
        let update = r#"{"update_id":1,"future_update":{"answer":42}}"#;
        let update: Update = serde_json::from_str(update).unwrap();

        assert_eq!(
            update.kind,
            UpdateKind::Error(serde_json::json!({"future_update": {"answer": 42}}))
        );
    }

    #[test]
    fn mentioned_users_includes_invite_link_creator_in_member_updates() {
        let update = |field: &str, creator: u64| {
            format!(
                r#"{{
                    "update_id": 1,
                    "{field}": {{
                        "chat": {{"id": -100, "title": "group", "type": "supergroup"}},
                        "from": {{"id": 1, "is_bot": false, "first_name": "performer"}},
                        "date": 1,
                        "old_chat_member": {{
                            "user": {{"id": 2, "is_bot": false, "first_name": "old"}},
                            "status": "member"
                        }},
                        "new_chat_member": {{
                            "user": {{"id": 3, "is_bot": false, "first_name": "new"}},
                            "status": "member"
                        }},
                        "invite_link": {{
                            "invite_link": "https://t.me/+invite",
                            "creator": {{"id": {creator}, "is_bot": false, "first_name": "creator"}},
                            "creates_join_request": false,
                            "is_primary": false,
                            "is_revoked": false
                        }}
                    }}
                }}"#
            )
        };

        for (field, creator) in [("my_chat_member", 4), ("chat_member", 5)] {
            let update: Update = serde_json::from_str(&update(field, creator)).unwrap();
            let ids: Vec<_> = update.mentioned_users().map(|user| user.id).collect();

            assert_eq!(ids, [UserId(1), UserId(3), UserId(creator)], "{field}");
        }
    }

    #[test]
    fn mentioned_users_includes_direct_update_users() {
        let business = r#"{
            "update_id": 1,
            "business_connection": {
                "id": "business",
                "user": {"id": 10, "is_bot": false, "first_name": "owner"},
                "user_chat_id": 10,
                "date": 1,
                "is_enabled": true
            }
        }"#;
        let managed = r#"{
            "update_id": 2,
            "managed_bot": {
                "user": {"id": 20, "is_bot": false, "first_name": "owner"},
                "bot": {"id": 21, "is_bot": true, "first_name": "bot"}
            }
        }"#;
        let join = r#"{
            "update_id": 3,
            "chat_join_request": {
                "chat": {"id": -100, "title": "group", "type": "supergroup"},
                "from": {"id": 30, "is_bot": false, "first_name": "joiner"},
                "user_chat_id": 30,
                "date": 1
            }
        }"#;

        let ids = |json: &str| {
            serde_json::from_str::<Update>(json)
                .unwrap()
                .mentioned_users()
                .map(|user| user.id)
                .collect::<Vec<_>>()
        };

        assert_eq!(ids(business), [UserId(10)]);
        assert_eq!(ids(managed), [UserId(20), UserId(21)]);
        assert_eq!(ids(join), [UserId(30)]);

        // ChatJoinRequest also contains the invite-link creator, who can
        // differ from the requesting user; duplicates are preserved when
        // both are the same user. `Update::from()` stays the requestor.
        let join_with_link = r#"{
            "update_id": 4,
            "chat_join_request": {
                "chat": {"id": -100, "title": "group", "type": "supergroup"},
                "from": {"id": 30, "is_bot": false, "first_name": "joiner"},
                "user_chat_id": 30,
                "date": 1,
                "invite_link": {
                    "invite_link": "https://t.me/+abc",
                    "creator": {"id": 31, "is_bot": false, "first_name": "admin"},
                    "creates_join_request": true,
                    "is_primary": true,
                    "is_revoked": false
                }
            }
        }"#;
        assert_eq!(ids(join_with_link), [UserId(30), UserId(31)]);
        let update: Update = serde_json::from_str(join_with_link).unwrap();
        assert_eq!(update.from().unwrap().id, UserId(30));

        let join_self_link = join_with_link.replace("\"id\": 31", "\"id\": 30");
        assert_eq!(ids(&join_self_link), [UserId(30), UserId(30)]);
    }

    #[test]
    fn error_kind_debug_redacts_payload() {
        // Audit B1-D21: the derived Debug printed the full retained
        // payload, which may carry passport/credential/payment fields.
        let kind = UpdateKind::Error(serde_json::json!({
            "passport_data": {"secret": "do-not-print-me"},
            "payment": {"token": "also-secret"},
        }));
        let debug = format!("{kind:?}");
        assert!(!debug.contains("do-not-print-me"), "{debug}");
        assert!(!debug.contains("also-secret"), "{debug}");
        assert!(debug.contains("2 fields"), "{debug}");

        // Non-object shapes are summarized by type/length only.
        let arr = format!("{:?}", UpdateKind::Error(serde_json::json!(["a", "b", "c"])));
        assert!(arr.contains("3 items"), "{arr}");
        assert!(!arr.contains("\"a\""), "{arr}");
    }
}
