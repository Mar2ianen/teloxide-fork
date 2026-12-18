#![allow(clippy::large_enum_variant)]

use std::num::NonZeroUsize;

use chrono::{DateTime, Utc};
use derive_more::derive::From;
use serde::{
    de,
    ser::{Error as _, SerializeMap},
    Deserialize, Deserializer, Serialize,
};
use serde_json::{Map, Value};
use url::Url;

mod nesting;

// Integration candidate only: pending real Workerd evidence and release review.
const CANDIDATE_MESSAGE_DEPTH: NonZeroUsize = NonZeroUsize::new(9).unwrap();
pub(in crate::types) mod wire;
pub use nesting::{MessageDepthError, RejectedMessageValue};

use crate::types::{
    message_policy::{self, CONFLICTING_DISCRIMINATORS, NO_DISCRIMINATOR},
    Animation, Audio, BareChatId, BusinessConnectionId, Chat, ChatBackground, ChatBoostAdded,
    ChatId, ChatOwnerChanged, ChatOwnerLeft, ChatShared, Checklist, ChecklistTaskId,
    ChecklistTasksAdded, ChecklistTasksDone, CommunityChatAdded, CommunityChatJoined,
    CommunityChatRemoved, Contact, Dice, DirectMessagePriceChanged, DirectMessagesTopic, Document,
    ExternalReplyInfo, ForumTopicClosed, ForumTopicCreated, ForumTopicEdited, ForumTopicReopened,
    Game, GeneralForumTopicHidden, GeneralForumTopicUnhidden, GiftInfo, Giveaway,
    GiveawayCompleted, GiveawayCreated, GiveawayWinners, InlineKeyboardMarkup, Invoice,
    LinkPreviewOptions, LivePhoto, Location, ManagedBotCreated, MaybeInaccessibleMessage,
    MessageAutoDeleteTimerChanged, MessageEntity, MessageEntityRef, MessageId, MessageOrigin,
    PaidMediaInfo, PaidMessagePriceChanged, PassportData, PhotoSize, Poll, PollOptionAdded,
    PollOptionDeleted, ProximityAlertTriggered, RefundedPayment, RichMessage, Sticker, Story,
    SuccessfulPayment, SuggestedPostApprovalFailed, SuggestedPostApproved, SuggestedPostDeclined,
    SuggestedPostInfo, SuggestedPostPaid, SuggestedPostRefunded, TextQuote, ThreadId, True,
    UniqueGiftInfo, UniqueJsonValue, User, UsersShared, Venue, Video, VideoChatEnded,
    VideoChatParticipantsInvited, VideoChatScheduled, VideoChatStarted, VideoNote, Voice,
    WebAppData, WriteAccessAllowed,
};

/// This object represents a message.
///
/// [The official docs](https://core.telegram.org/bots/api#message).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Message {
    /// Unique message identifier inside this chat.
    #[serde(flatten)]
    pub id: MessageId,

    /// Unique identifier of a message thread to which the message belongs; for
    /// supergroups only.
    #[serde(rename = "message_thread_id")]
    pub thread_id: Option<ThreadId>,

    /// Information about the direct messages chat topic that contains the
    /// message
    pub direct_messages_topic: Option<DirectMessagesTopic>,

    /// Sender, empty for messages sent to channels.
    pub from: Option<User>,

    /// Sender of the message, sent on behalf of a chat. The channel itself for
    /// channel messages. The supergroup itself for messages from anonymous
    /// group administrators. The linked channel for messages automatically
    /// forwarded to the discussion group
    pub sender_chat: Option<Chat>,

    /// Tag or custom title of the sender of the message; for supergroups only.
    pub sender_tag: Option<String>,

    /// Date the message was sent in Unix time.
    #[serde(with = "crate::types::serde_date_from_unix_timestamp")]
    #[cfg_attr(test, schemars(with = "i64"))]
    pub date: DateTime<Utc>,

    /// Conversation the message belongs to.
    pub chat: Chat,

    /// `true`, if the message is sent to a forum topic.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_topic_message: bool,

    /// Information about suggested post parameters if the message is a
    /// suggested post in a channel direct messages chat. If the message is an
    /// approved or declined suggested post, then it can't be edited.
    pub suggested_post_info: Option<SuggestedPostInfo>,

    /// `true`, if the message is a paid post. Note that such posts must not be
    /// deleted for 24 hours to receive the payment and can't be edited.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_paid_post: bool,

    /// Bot through which the message was sent.
    pub via_bot: Option<User>,

    /// The bot that actually sent the message on behalf of the business
    /// account. Available only for outgoing messages sent on behalf of the
    /// connected business account.
    pub sender_business_bot: Option<User>,

    /// User that received an outgoing ephemeral message.
    pub receiver_user: Option<User>,

    /// Identifier of an outgoing ephemeral message.
    pub ephemeral_message_id: Option<i32>,

    #[serde(flatten)]
    kind: MessageKind,
}

impl<'de> Deserialize<'de> for Message {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        wire::deserialize(deserializer)
    }
}

/// Owned fields used to construct or edit a Message without exposing its
/// live recursive content for unchecked mutation.
///
/// Use [`Message::into_parts`] to keep unrelated fields when replacing a
/// message's content, or construct the parts directly.
#[derive(Clone, Debug, PartialEq)]
pub struct MessageParts {
    pub id: MessageId,
    pub thread_id: Option<ThreadId>,
    pub direct_messages_topic: Option<DirectMessagesTopic>,
    pub from: Option<User>,
    pub sender_chat: Option<Chat>,
    pub sender_tag: Option<String>,
    pub date: DateTime<Utc>,
    pub chat: Chat,
    pub is_topic_message: bool,
    pub suggested_post_info: Option<SuggestedPostInfo>,
    pub is_paid_post: bool,
    pub via_bot: Option<User>,
    pub sender_business_bot: Option<User>,
    pub receiver_user: Option<User>,
    pub ephemeral_message_id: Option<i32>,
    pub kind: MessageKind,
}

impl Message {
    /// Borrow the typed content of this message.
    #[must_use]
    pub const fn kind(&self) -> &MessageKind {
        &self.kind
    }

    /// Take ownership of the typed content.
    #[must_use]
    pub fn into_kind(self) -> MessageKind {
        self.kind
    }

    /// Take ownership of every field, including the typed content.
    #[must_use]
    pub fn into_parts(self) -> MessageParts {
        let Self {
            id,
            thread_id,
            direct_messages_topic,
            from,
            sender_chat,
            sender_tag,
            date,
            chat,
            is_topic_message,
            suggested_post_info,
            is_paid_post,
            via_bot,
            sender_business_bot,
            receiver_user,
            ephemeral_message_id,
            kind,
        } = self;
        MessageParts {
            id,
            thread_id,
            direct_messages_topic,
            from,
            sender_chat,
            sender_tag,
            date,
            chat,
            is_topic_message,
            suggested_post_info,
            is_paid_post,
            via_bot,
            sender_business_bot,
            receiver_user,
            ephemeral_message_id,
            kind,
        }
    }

    /// Assemble a message after checking the number of typed nodes on each
    /// path. The proposed parts can be recovered if the check fails.
    pub fn try_from_parts(parts: MessageParts) -> Result<Self, RejectedMessageValue<MessageParts>> {
        if let Err(reason) = nesting::check_kind(&parts.kind, CANDIDATE_MESSAGE_DEPTH) {
            return Err(RejectedMessageValue::new(reason, parts));
        }
        let MessageParts {
            id,
            thread_id,
            direct_messages_topic,
            from,
            sender_chat,
            sender_tag,
            date,
            chat,
            is_topic_message,
            suggested_post_info,
            is_paid_post,
            via_bot,
            sender_business_bot,
            receiver_user,
            ephemeral_message_id,
            kind,
        } = parts;
        Ok(Self {
            id,
            thread_id,
            direct_messages_topic,
            from,
            sender_chat,
            sender_tag,
            date,
            chat,
            is_topic_message,
            suggested_post_info,
            is_paid_post,
            via_bot,
            sender_business_bot,
            receiver_user,
            ephemeral_message_id,
            kind,
        })
    }

    /// Replace the typed content after checking the number of nodes on each
    /// path. Success returns the previous content; on failure this message
    /// remains unchanged and the proposed content can be recovered.
    pub fn try_replace_kind(
        &mut self,
        kind: MessageKind,
    ) -> Result<MessageKind, RejectedMessageValue<MessageKind>> {
        if let Err(reason) = nesting::check_kind(&kind, CANDIDATE_MESSAGE_DEPTH) {
            return Err(RejectedMessageValue::new(reason, kind));
        }
        Ok(std::mem::replace(&mut self.kind, kind))
    }
}

// FIXME: this could be a use-case for serde mixed-tags, some variants need to
//        untagged (`MessageCommon` as an example), while other need to be
//        tagged (e.g.: Forum*)
#[derive(Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum MessageKind {
    Giveaway(MessageGiveaway),
    GiveawayCompleted(MessageGiveawayCompleted),
    GiveawayCreated(MessageGiveawayCreated),
    GiveawayWinners(MessageGiveawayWinners),
    NewChatMembers(MessageNewChatMembers),
    LeftChatMember(MessageLeftChatMember),
    NewChatTitle(MessageNewChatTitle),
    NewChatPhoto(MessageNewChatPhoto),
    DeleteChatPhoto(MessageDeleteChatPhoto),
    GroupChatCreated(MessageGroupChatCreated),
    SupergroupChatCreated(MessageSupergroupChatCreated),
    ChannelChatCreated(MessageChannelChatCreated),
    MessageAutoDeleteTimerChanged(MessageMessageAutoDeleteTimerChanged),
    Pinned(MessagePinned),
    ChatShared(MessageChatShared),
    UsersShared(MessageUsersShared),
    Invoice(MessageInvoice),
    SuccessfulPayment(MessageSuccessfulPayment),
    RefundedPayment(MessageRefundedPayment),
    ConnectedWebsite(MessageConnectedWebsite),
    WriteAccessAllowed(MessageWriteAccessAllowed),
    PassportData(MessagePassportData),
    Dice(MessageDice),
    ProximityAlertTriggered(MessageProximityAlertTriggered),
    ChatBoostAdded(MessageChatBoostAdded),
    ChatBackground(MessageChatBackground),
    ChecklistTasksDone(MessageChecklistTasksDone),
    ChecklistTasksAdded(MessageChecklistTasksAdded),
    CommunityChatAdded(MessageCommunityChatAdded),
    CommunityChatJoined(MessageCommunityChatJoined),
    TonWalletTransfer(MessageTonWalletTransfer),
    PaidMessagesWaived(MessagePaidMessagesWaived),
    CommunityChatRemoved(MessageCommunityChatRemoved),
    DirectMessagePriceChanged(MessageDirectMessagePriceChanged),
    ForumTopicCreated(MessageForumTopicCreated),
    ForumTopicEdited(MessageForumTopicEdited),
    ForumTopicClosed(MessageForumTopicClosed),
    ForumTopicReopened(MessageForumTopicReopened),
    GeneralForumTopicHidden(MessageGeneralForumTopicHidden),
    GeneralForumTopicUnhidden(MessageGeneralForumTopicUnhidden),
    PaidMessagePriceChanged(MessagePaidMessagePriceChanged),
    SuggestedPostApproved(MessageSuggestedPostApproved),
    SuggestedPostApprovalFailed(MessageSuggestedPostApprovalFailed),
    SuggestedPostDeclined(MessageSuggestedPostDeclined),
    SuggestedPostPaid(MessageSuggestedPostPaid),
    SuggestedPostRefunded(MessageSuggestedPostRefunded),
    GiftInfo(MessageGiftInfo),
    GiftUpgradeSent(MessageGiftUpgradeSent),
    UniqueGiftInfo(MessageUniqueGiftInfo),
    ChatOwnerLeft(MessageChatOwnerLeft),
    ChatOwnerChanged(MessageChatOwnerChanged),
    ManagedBotCreated(MessageManagedBotCreated),
    PollOptionAdded(MessagePollOptionAdded),
    PollOptionDeleted(MessagePollOptionDeleted),
    VideoChatScheduled(MessageVideoChatScheduled),
    VideoChatStarted(MessageVideoChatStarted),
    VideoChatEnded(MessageVideoChatEnded),
    VideoChatParticipantsInvited(MessageVideoChatParticipantsInvited),
    WebAppData(MessageWebAppData),
    Common(MessageCommon),
    /// An empty, content-less message, that can appear in callback queries
    /// attached to old messages.
    Empty {},
    /// Message content that this version of teloxide does not recognize.
    ///
    /// The content fields are preserved as JSON values, not original bytes.
    /// They are opaque: typed content getters such as [`Message::text`] and
    /// [`Message::caption`] return `None` for this variant. This variant is not
    /// a validation or authorization decision for forwarding the content
    /// elsewhere. Common metadata is retained as typed fields separately from
    /// the opaque content.
    Unknown(#[serde(serialize_with = "serialize_unknown_message_content")] UnknownMessageContent),
}

impl std::fmt::Debug for MessageKind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        macro_rules! debug_tuple_variants {
            ($($variant:ident),* $(,)?) => {
                match self {
                    $(Self::$variant(value) => formatter
                        .debug_tuple(stringify!($variant))
                        .field(value)
                        .finish(),)*
                    Self::Empty {} => formatter.write_str("Empty"),
                    Self::Unknown(_) => formatter.write_str("Unknown(<opaque>)"),
                }
            };
        }

        debug_tuple_variants!(
            Giveaway,
            GiveawayCompleted,
            GiveawayCreated,
            GiveawayWinners,
            NewChatMembers,
            LeftChatMember,
            NewChatTitle,
            NewChatPhoto,
            DeleteChatPhoto,
            GroupChatCreated,
            SupergroupChatCreated,
            ChannelChatCreated,
            MessageAutoDeleteTimerChanged,
            Pinned,
            ChatShared,
            UsersShared,
            Invoice,
            SuccessfulPayment,
            RefundedPayment,
            ConnectedWebsite,
            WriteAccessAllowed,
            PassportData,
            Dice,
            ProximityAlertTriggered,
            ChatBoostAdded,
            ChatBackground,
            ChecklistTasksDone,
            ChecklistTasksAdded,
            CommunityChatAdded,
            CommunityChatJoined,
            TonWalletTransfer,
            PaidMessagesWaived,
            CommunityChatRemoved,
            DirectMessagePriceChanged,
            ForumTopicCreated,
            ForumTopicEdited,
            ForumTopicClosed,
            ForumTopicReopened,
            GeneralForumTopicHidden,
            GeneralForumTopicUnhidden,
            PaidMessagePriceChanged,
            SuggestedPostApproved,
            SuggestedPostApprovalFailed,
            SuggestedPostDeclined,
            SuggestedPostPaid,
            SuggestedPostRefunded,
            GiftInfo,
            GiftUpgradeSent,
            UniqueGiftInfo,
            ChatOwnerLeft,
            ChatOwnerChanged,
            ManagedBotCreated,
            PollOptionAdded,
            PollOptionDeleted,
            VideoChatScheduled,
            VideoChatStarted,
            VideoChatEnded,
            VideoChatParticipantsInvited,
            WebAppData,
            Common,
        )
    }
}

fn serialize_unknown_message_content<S>(
    content: &UnknownMessageContent,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    if content.content.is_empty() {
        return Err(S::Error::custom(
            "unknown message content must contain at least one opaque field",
        ));
    }

    #[derive(Serialize)]
    struct UnknownMessageContentRef<'a> {
        #[serde(flatten)]
        content: &'a Map<String, Value>,
        #[serde(flatten)]
        metadata: &'a MessageCommonMetadata,
    }

    UnknownMessageContentRef { content: &content.content, metadata: &content.metadata }
        .serialize(serializer)
}

impl<'de> Deserialize<'de> for MessageKind {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        // Deserializing nested variants through an owned JSON value can
        // use much more stack than the original wire depth suggests.
        // Leave the wire contract unchanged; grow before each conversion.
        stacker::maybe_grow(1024 * 1024, 4 * 1024 * 1024, || {
            Self::deserialize_with_stack(deserializer)
        })
    }
}

impl MessageKind {
    fn deserialize_with_stack<'de, D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let UniqueJsonValue(value) = UniqueJsonValue::deserialize(deserializer)?;
        Self::decode_wire_value(value)
    }

    fn decode_wire_value<E: de::Error>(value: Value) -> Result<Self, E> {
        let selected = classify_message_content(&value).map_err(de::Error::custom)?;
        let selected_field = selected.and_then(message_discriminator_field);

        macro_rules! deserialize_variant {
            ($field:literal, $variant:ident, $ty:ty) => {
                if selected_field == Some($field) {
                    return serde_json::from_value::<$ty>(value)
                        .map(Self::$variant)
                        .map_err(de::Error::custom);
                }
            };
        }

        deserialize_variant!("new_chat_members", NewChatMembers, MessageNewChatMembers);
        deserialize_variant!("left_chat_member", LeftChatMember, MessageLeftChatMember);
        deserialize_variant!("new_chat_title", NewChatTitle, MessageNewChatTitle);
        deserialize_variant!("new_chat_photo", NewChatPhoto, MessageNewChatPhoto);
        deserialize_variant!("delete_chat_photo", DeleteChatPhoto, MessageDeleteChatPhoto);
        deserialize_variant!("group_chat_created", GroupChatCreated, MessageGroupChatCreated);
        deserialize_variant!(
            "supergroup_chat_created",
            SupergroupChatCreated,
            MessageSupergroupChatCreated
        );
        deserialize_variant!("channel_chat_created", ChannelChatCreated, MessageChannelChatCreated);
        deserialize_variant!(
            "message_auto_delete_timer_changed",
            MessageAutoDeleteTimerChanged,
            MessageMessageAutoDeleteTimerChanged
        );
        deserialize_variant!("pinned_message", Pinned, MessagePinned);
        deserialize_variant!("chat_shared", ChatShared, MessageChatShared);
        deserialize_variant!("users_shared", UsersShared, MessageUsersShared);
        deserialize_variant!("invoice", Invoice, MessageInvoice);
        deserialize_variant!("successful_payment", SuccessfulPayment, MessageSuccessfulPayment);
        deserialize_variant!("refunded_payment", RefundedPayment, MessageRefundedPayment);
        deserialize_variant!("connected_website", ConnectedWebsite, MessageConnectedWebsite);
        deserialize_variant!("write_access_allowed", WriteAccessAllowed, MessageWriteAccessAllowed);
        deserialize_variant!("passport_data", PassportData, MessagePassportData);
        deserialize_variant!("dice", Dice, MessageDice);
        deserialize_variant!(
            "proximity_alert_triggered",
            ProximityAlertTriggered,
            MessageProximityAlertTriggered
        );
        deserialize_variant!("boost_added", ChatBoostAdded, MessageChatBoostAdded);
        deserialize_variant!("chat_background_set", ChatBackground, MessageChatBackground);
        deserialize_variant!("checklist_tasks_done", ChecklistTasksDone, MessageChecklistTasksDone);
        deserialize_variant!(
            "checklist_tasks_added",
            ChecklistTasksAdded,
            MessageChecklistTasksAdded
        );
        deserialize_variant!("ton_wallet_transfer", TonWalletTransfer, MessageTonWalletTransfer);
        deserialize_variant!("paid_messages_waived", PaidMessagesWaived, MessagePaidMessagesWaived);
        deserialize_variant!("community_chat_added", CommunityChatAdded, MessageCommunityChatAdded);
        deserialize_variant!(
            "community_chat_joined",
            CommunityChatJoined,
            MessageCommunityChatJoined
        );
        deserialize_variant!(
            "community_chat_removed",
            CommunityChatRemoved,
            MessageCommunityChatRemoved
        );
        deserialize_variant!(
            "direct_message_price_changed",
            DirectMessagePriceChanged,
            MessageDirectMessagePriceChanged
        );
        deserialize_variant!("forum_topic_created", ForumTopicCreated, MessageForumTopicCreated);
        deserialize_variant!("forum_topic_edited", ForumTopicEdited, MessageForumTopicEdited);
        deserialize_variant!("forum_topic_closed", ForumTopicClosed, MessageForumTopicClosed);
        deserialize_variant!("forum_topic_reopened", ForumTopicReopened, MessageForumTopicReopened);
        deserialize_variant!(
            "general_forum_topic_hidden",
            GeneralForumTopicHidden,
            MessageGeneralForumTopicHidden
        );
        deserialize_variant!(
            "general_forum_topic_unhidden",
            GeneralForumTopicUnhidden,
            MessageGeneralForumTopicUnhidden
        );
        deserialize_variant!("giveaway", Giveaway, MessageGiveaway);
        deserialize_variant!("giveaway_completed", GiveawayCompleted, MessageGiveawayCompleted);
        deserialize_variant!("giveaway_created", GiveawayCreated, MessageGiveawayCreated);
        deserialize_variant!("giveaway_winners", GiveawayWinners, MessageGiveawayWinners);
        deserialize_variant!(
            "paid_message_price_changed",
            PaidMessagePriceChanged,
            MessagePaidMessagePriceChanged
        );
        deserialize_variant!(
            "suggested_post_approved",
            SuggestedPostApproved,
            MessageSuggestedPostApproved
        );
        deserialize_variant!(
            "suggested_post_approval_failed",
            SuggestedPostApprovalFailed,
            MessageSuggestedPostApprovalFailed
        );
        deserialize_variant!(
            "suggested_post_declined",
            SuggestedPostDeclined,
            MessageSuggestedPostDeclined
        );
        deserialize_variant!("suggested_post_paid", SuggestedPostPaid, MessageSuggestedPostPaid);
        deserialize_variant!(
            "suggested_post_refunded",
            SuggestedPostRefunded,
            MessageSuggestedPostRefunded
        );
        deserialize_variant!("gift", GiftInfo, MessageGiftInfo);
        deserialize_variant!("gift_upgrade_sent", GiftUpgradeSent, MessageGiftUpgradeSent);
        deserialize_variant!("unique_gift", UniqueGiftInfo, MessageUniqueGiftInfo);
        deserialize_variant!("chat_owner_left", ChatOwnerLeft, MessageChatOwnerLeft);
        deserialize_variant!("chat_owner_changed", ChatOwnerChanged, MessageChatOwnerChanged);
        deserialize_variant!("managed_bot_created", ManagedBotCreated, MessageManagedBotCreated);
        deserialize_variant!("poll_option_added", PollOptionAdded, MessagePollOptionAdded);
        deserialize_variant!("poll_option_deleted", PollOptionDeleted, MessagePollOptionDeleted);
        deserialize_variant!("video_chat_scheduled", VideoChatScheduled, MessageVideoChatScheduled);
        deserialize_variant!("video_chat_started", VideoChatStarted, MessageVideoChatStarted);
        deserialize_variant!("video_chat_ended", VideoChatEnded, MessageVideoChatEnded);
        deserialize_variant!(
            "video_chat_participants_invited",
            VideoChatParticipantsInvited,
            MessageVideoChatParticipantsInvited
        );
        deserialize_variant!("web_app_data", WebAppData, MessageWebAppData);

        if selected_field.is_some_and(|field| {
            message_discriminator_code(field)
                .is_some_and(|code| !message_policy::is_media_discriminator(code))
        }) {
            return Err(de::Error::custom(
                "recognized service discriminator has no concrete message decoder",
            ));
        }

        if selected_field.is_some_and(|field| {
            message_discriminator_code(field).is_some_and(message_policy::is_media_discriminator)
        }) {
            return serde_json::from_value::<MessageCommon>(value)
                .map(Self::Common)
                .map_err(de::Error::custom);
        }

        match value {
            Value::Object(mut fields) => {
                let had_common_metadata =
                    MESSAGE_COMMON_FIELDS.iter().any(|field| fields.contains_key(*field));
                for field in MESSAGE_HEADER_FIELDS {
                    fields.remove(*field);
                }

                let mut metadata_fields = Map::new();
                for field in MESSAGE_COMMON_FIELDS {
                    if let Some(value) = fields.remove(*field) {
                        metadata_fields.insert((*field).to_owned(), value);
                    }
                }
                let metadata = serde_json::from_value(Value::Object(metadata_fields))
                    .map_err(de::Error::custom)?;

                if fields.is_empty() {
                    if had_common_metadata {
                        return Err(de::Error::custom(
                            "common message metadata requires recognized or unknown content",
                        ));
                    }
                    return Ok(Self::Empty {});
                }

                Ok(Self::Unknown(UnknownMessageContent { content: fields, metadata }))
            }
            _ => Err(de::Error::custom("message content must be a JSON object")),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MessageMediaKind {
    Animation,
    Audio,
    Contact,
    Document,
    PaidMedia,
    Game,
    Venue,
    Location,
    Photo,
    LivePhoto,
    RichMessage,
    Widget,
    Poll,
    Checklist,
    Sticker,
    Story,
    Text,
    Video,
    VideoNote,
    Voice,
    MigrationTo,
    MigrationFrom,
}

const MESSAGE_MEDIA_FIELDS: &[(&str, MessageMediaKind)] = &[
    ("animation", MessageMediaKind::Animation),
    ("audio", MessageMediaKind::Audio),
    ("contact", MessageMediaKind::Contact),
    ("document", MessageMediaKind::Document),
    ("paid_media", MessageMediaKind::PaidMedia),
    ("game", MessageMediaKind::Game),
    ("venue", MessageMediaKind::Venue),
    ("location", MessageMediaKind::Location),
    ("photo", MessageMediaKind::Photo),
    ("live_photo", MessageMediaKind::LivePhoto),
    ("rich_message", MessageMediaKind::RichMessage),
    ("widget", MessageMediaKind::Widget),
    ("poll", MessageMediaKind::Poll),
    ("checklist", MessageMediaKind::Checklist),
    ("sticker", MessageMediaKind::Sticker),
    ("story", MessageMediaKind::Story),
    ("text", MessageMediaKind::Text),
    ("video", MessageMediaKind::Video),
    ("video_note", MessageMediaKind::VideoNote),
    ("voice", MessageMediaKind::Voice),
    ("migrate_to_chat_id", MessageMediaKind::MigrationTo),
    ("migrate_from_chat_id", MessageMediaKind::MigrationFrom),
];

const MESSAGE_MEDIA_DISCRIMINATOR_CODES: &[u8] = &[
    message_policy::ANIMATION,
    message_policy::AUDIO,
    message_policy::CONTACT,
    message_policy::DOCUMENT,
    message_policy::PAID_MEDIA,
    message_policy::GAME,
    message_policy::VENUE,
    message_policy::LOCATION,
    message_policy::PHOTO,
    message_policy::LIVE_PHOTO,
    message_policy::RICH_MESSAGE,
    message_policy::WIDGET,
    message_policy::POLL,
    message_policy::CHECKLIST,
    message_policy::STICKER,
    message_policy::STORY,
    message_policy::TEXT,
    message_policy::VIDEO,
    message_policy::VIDEO_NOTE,
    message_policy::VOICE,
    message_policy::MIGRATION_TO,
    message_policy::MIGRATION_FROM,
];

const MESSAGE_MEDIA_AUXILIARY_FIELDS: &[&str] = &[
    "caption",
    "caption_entities",
    "entities",
    "link_preview_options",
    "media_group_id",
    "show_caption_above_media",
    "has_media_spoiler",
];

const MESSAGE_HEADER_FIELDS: &[&str] = &[
    "message_id",
    "message_thread_id",
    "direct_messages_topic",
    "from",
    "sender_chat",
    "sender_tag",
    "date",
    "chat",
    "is_topic_message",
    "suggested_post_info",
    "is_paid_post",
    "via_bot",
    "sender_business_bot",
    "receiver_user",
    "ephemeral_message_id",
];

const MESSAGE_COMMON_FIELDS: &[&str] = &[
    "author_signature",
    "paid_star_count",
    "effect_id",
    "forward_origin",
    "reply_to_message",
    "external_reply",
    "quote",
    "reply_to_story",
    "reply_to_checklist_task_id",
    "reply_to_poll_option_id",
    "guest_query_id",
    "guest_bot_caller_user",
    "guest_bot_caller_chat",
    "sender_boost_count",
    "edit_date",
    "reply_markup",
    "is_automatic_forward",
    "has_protected_content",
    "is_from_offline",
    "business_connection_id",
];

const MESSAGE_SERVICE_FIELDS: &[&str] = &[
    "new_chat_members",
    "left_chat_member",
    "new_chat_title",
    "new_chat_photo",
    "delete_chat_photo",
    "group_chat_created",
    "supergroup_chat_created",
    "channel_chat_created",
    "message_auto_delete_timer_changed",
    "pinned_message",
    "chat_shared",
    "users_shared",
    "invoice",
    "successful_payment",
    "refunded_payment",
    "connected_website",
    "write_access_allowed",
    "passport_data",
    "dice",
    "proximity_alert_triggered",
    "boost_added",
    "chat_background_set",
    "checklist_tasks_done",
    "checklist_tasks_added",
    "ton_wallet_transfer",
    "paid_messages_waived",
    "community_chat_added",
    "community_chat_joined",
    "community_chat_removed",
    "direct_message_price_changed",
    "forum_topic_created",
    "forum_topic_edited",
    "forum_topic_closed",
    "forum_topic_reopened",
    "general_forum_topic_hidden",
    "general_forum_topic_unhidden",
    "giveaway",
    "giveaway_completed",
    "giveaway_created",
    "giveaway_winners",
    "paid_message_price_changed",
    "suggested_post_approved",
    "suggested_post_approval_failed",
    "suggested_post_declined",
    "suggested_post_paid",
    "suggested_post_refunded",
    "gift",
    "gift_upgrade_sent",
    "unique_gift",
    "chat_owner_left",
    "chat_owner_changed",
    "managed_bot_created",
    "poll_option_added",
    "poll_option_deleted",
    "video_chat_scheduled",
    "video_chat_started",
    "video_chat_ended",
    "video_chat_participants_invited",
    "web_app_data",
];

/// Applies the shared service/media discriminator and ownership policy before
/// any concrete message type is deserialized.
fn classify_message_content(value: &Value) -> Result<Option<u8>, &'static str> {
    let object = value.as_object().ok_or("message content must be a JSON object")?;
    // Each object key is unique, and every recognized discriminator belongs to
    // one of these tables.
    let mut discriminators = [0; MESSAGE_MEDIA_FIELDS.len() + MESSAGE_SERVICE_FIELDS.len()];
    let mut discriminator_count = 0;
    for field in object.keys() {
        if let Some(discriminator) = message_discriminator_code(field) {
            let Some(next_count) = message_policy::push_discriminator(
                &mut discriminators,
                discriminator_count,
                discriminator,
            ) else {
                return Err("message content has too many discriminator fields");
            };
            discriminator_count = next_count;
        }
    }
    let selected = message_policy::classify_discriminators(&discriminators[..discriminator_count]);

    if selected == CONFLICTING_DISCRIMINATORS {
        return Err("message content has conflicting service or media discriminators");
    }
    if selected == NO_DISCRIMINATOR {
        let has_auxiliary = object.keys().any(|field| is_message_media_auxiliary_field(field));
        let has_unknown_content =
            object.keys().any(|field| is_unknown_message_content_field(field));
        if has_auxiliary && !has_unknown_content {
            return Err("message content has a known media field without its owning discriminator");
        }
        return Ok(None);
    }

    for field in object.keys() {
        if let Some(field_code) = message_content_field_code(field) {
            if !message_policy::field_is_owned(selected, field_code) {
                return Err("known message field is not owned by the selected content variant");
            }
        }
    }

    validate_compatibility_aliases(object)?;
    Ok(Some(selected))
}

fn message_discriminator_code(field: &str) -> Option<u8> {
    MESSAGE_MEDIA_FIELDS
        .iter()
        .position(|(candidate, _)| *candidate == field)
        .map(|index| MESSAGE_MEDIA_DISCRIMINATOR_CODES[index])
        .or_else(|| {
            MESSAGE_SERVICE_FIELDS
                .iter()
                .position(|candidate| *candidate == field)
                .map(|index| message_policy::FIRST_SERVICE_DISCRIMINATOR + index as u8)
        })
}

fn message_discriminator_field(code: u8) -> Option<&'static str> {
    if message_policy::is_media_discriminator(code) {
        return MESSAGE_MEDIA_DISCRIMINATOR_CODES
            .iter()
            .position(|candidate| *candidate == code)
            .and_then(|index| MESSAGE_MEDIA_FIELDS.get(index))
            .map(|(field, _)| *field);
    }

    if code >= message_policy::FIRST_SERVICE_DISCRIMINATOR {
        MESSAGE_SERVICE_FIELDS
            .get(usize::from(code - message_policy::FIRST_SERVICE_DISCRIMINATOR))
            .copied()
    } else {
        None
    }
}

fn message_content_field_code(field: &str) -> Option<u8> {
    message_discriminator_code(field).or_else(|| match field {
        "caption" => Some(message_policy::CAPTION),
        "caption_entities" => Some(message_policy::CAPTION_ENTITIES),
        "entities" => Some(message_policy::ENTITIES),
        "link_preview_options" => Some(message_policy::LINK_PREVIEW_OPTIONS),
        "media_group_id" => Some(message_policy::MEDIA_GROUP_ID),
        "show_caption_above_media" => Some(message_policy::SHOW_CAPTION_ABOVE_MEDIA),
        "has_media_spoiler" => Some(message_policy::HAS_MEDIA_SPOILER),
        _ => None,
    })
}

fn is_message_media_auxiliary_field(field: &str) -> bool {
    MESSAGE_MEDIA_AUXILIARY_FIELDS.contains(&field)
}

/// A field that is not part of the known header, common, or content schema can
/// be a discriminator introduced by a future Bot API version. If one is
/// present, known auxiliary fields may accompany it and must remain opaque
/// instead of turning the message into a typed variant.
fn is_unknown_message_content_field(field: &str) -> bool {
    !is_known_message_field(field)
}

fn validate_compatibility_aliases(
    object: &serde_json::Map<String, Value>,
) -> Result<(), &'static str> {
    if object.contains_key("animation") && object.contains_key("document") {
        Document::deserialize(&object["document"])
            .map_err(|_| "malformed document compatibility alias")?;
    }
    if object.contains_key("venue") && object.contains_key("location") {
        Location::deserialize(&object["location"])
            .map_err(|_| "malformed location compatibility alias")?;
    }
    Ok(())
}

fn classify_media_kind(value: &Value) -> Result<Option<MessageMediaKind>, &'static str> {
    match classify_message_content(value)? {
        None => Ok(None),
        Some(code) if message_policy::is_media_discriminator(code) => {
            MESSAGE_MEDIA_DISCRIMINATOR_CODES
                .iter()
                .position(|candidate| *candidate == code)
                .and_then(|index| MESSAGE_MEDIA_FIELDS.get(index))
                .map(|(_, kind)| Some(*kind))
                .ok_or("invalid media discriminator")
        }
        Some(_) => Err("message content is a service message, not a media message"),
    }
}

fn is_known_message_field(key: &str) -> bool {
    is_message_header_field(key) || is_message_common_field(key) || is_message_kind_field(key)
}

fn is_message_header_field(key: &str) -> bool {
    MESSAGE_HEADER_FIELDS.contains(&key)
}

fn is_message_common_field(key: &str) -> bool {
    MESSAGE_COMMON_FIELDS.contains(&key)
}

fn is_message_kind_field(key: &str) -> bool {
    MESSAGE_MEDIA_FIELDS.iter().any(|(field, _)| *field == key)
        || MESSAGE_MEDIA_AUXILIARY_FIELDS.contains(&key)
        || MESSAGE_SERVICE_FIELDS.contains(&key)
}

/// Unique identifier of the message effect added to the message
#[derive(
    Default,
    Clone,
    Debug,
    derive_more::Display,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    From
)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(transparent)]
#[from(&'static str, String)]
pub struct EffectId(pub String);

/// Additional top-level fields preserved from a message parsed as
/// [`MessageCommon`] when this version of teloxide does not recognize them.
///
/// Values are retained as JSON values, not as their original bytes. Known
/// Bot API message fields cannot be inserted into this map or serialized from
/// it, preventing extension data from overriding typed fields. This does not
/// preserve unknown fields inside nested media, service-message payloads, or
/// message-header fields; an otherwise unrecognized content object is instead
/// represented by [`MessageKind::Unknown`]. Its `Debug` output reveals only the
/// number of retained fields.
#[derive(Clone, Default, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageApiKwargs(Map<String, Value>);

impl std::fmt::Debug for MessageApiKwargs {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("MessageApiKwargs").field("field_count", &self.0.len()).finish()
    }
}

impl MessageApiKwargs {
    /// Returns the preserved value for `key`, if present.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.get(key)
    }

    /// Returns the preserved fields.
    pub fn iter(&self) -> impl Iterator<Item = (&String, &Value)> {
        self.0.iter()
    }

    /// Returns whether there are no preserved fields.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Inserts an unrecognized field.
    ///
    /// Inserting a key already used by a typed Bot API message field returns
    /// an error rather than allowing it to shadow the typed value.
    pub fn try_insert(
        &mut self,
        key: impl Into<String>,
        value: Value,
    ) -> Result<Option<Value>, MessageApiKwargsError> {
        let key = key.into();
        if is_known_message_field(&key) {
            return Err(MessageApiKwargsError { field: key });
        }
        Ok(self.0.insert(key, value))
    }
}

/// Error returned when a `MessageApiKwargs` key collides with a known field.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MessageApiKwargsError {
    field: String,
}

impl std::fmt::Display for MessageApiKwargsError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "message extension field `{}` is a known Bot API field", self.field)
    }
}

impl std::error::Error for MessageApiKwargsError {}

impl Serialize for MessageApiKwargs {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (key, value) in &self.0 {
            if is_known_message_field(key) {
                return Err(S::Error::custom(format!(
                    "message extension field `{key}` is a known Bot API field"
                )));
            }
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for MessageApiKwargs {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct MessageApiKwargsVisitor;

        impl<'de> de::Visitor<'de> for MessageApiKwargsVisitor {
            type Value = MessageApiKwargs;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a map of message extension fields")
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: de::MapAccess<'de>,
            {
                let mut fields = Map::new();
                while let Some(key) = map.next_key::<String>()? {
                    if is_known_message_field(&key) {
                        // The MessageKind boundary checks decoded duplicates
                        // before this flattened map is deserialized.
                        map.next_value::<de::IgnoredAny>()?;
                    } else {
                        let value = map.next_value::<Value>()?;
                        fields.insert(key, value);
                    }
                }
                Ok(MessageApiKwargs(fields))
            }
        }

        // `MessageCommon` has two flattened consumers: `MediaKind` and this
        // extension map. Serde's untagged `MediaKind` does not claim fields
        // from the flattened stream, so discard its recognized keys here to
        // keep them owned solely by the typed media representation.
        deserializer.deserialize_map(MessageApiKwargsVisitor)
    }
}

/// Typed fields shared by messages whose content kind is not recognized.
///
/// Unknown content stays opaque; these fields are parsed independently so
/// callers can still observe protection, provenance, reply, and business
/// metadata without treating the content as a known media type.
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageCommonMetadata {
    pub author_signature: Option<String>,
    pub paid_star_count: Option<u32>,
    pub effect_id: Option<EffectId>,
    pub forward_origin: Option<MessageOrigin>,
    pub reply_to_message: Option<Box<Message>>,
    pub external_reply: Option<ExternalReplyInfo>,
    pub quote: Option<TextQuote>,
    pub reply_to_story: Option<Story>,
    pub reply_to_checklist_task_id: Option<ChecklistTaskId>,
    pub reply_to_poll_option_id: Option<String>,
    pub guest_query_id: Option<String>,
    pub guest_bot_caller_user: Option<User>,
    pub guest_bot_caller_chat: Option<Chat>,
    pub sender_boost_count: Option<u16>,
    #[serde(default, with = "crate::types::serde_opt_date_from_unix_timestamp")]
    #[cfg_attr(test, schemars(with = "Option<i64>"))]
    pub edit_date: Option<DateTime<Utc>>,
    pub reply_markup: Option<InlineKeyboardMarkup>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_automatic_forward: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_protected_content: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_from_offline: bool,
    pub business_connection_id: Option<BusinessConnectionId>,
}

/// Opaque future content and independently typed common metadata.
///
/// The content map is immutable after construction so known Bot API fields
/// cannot shadow the separately stored metadata or an active content variant.
#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct UnknownMessageContent {
    // Mirror the custom serializer's wire-level flattening in test schemas.
    #[cfg_attr(test, serde(flatten))]
    content: Map<String, Value>,
    #[cfg_attr(test, serde(flatten))]
    metadata: MessageCommonMetadata,
}

impl std::fmt::Debug for UnknownMessageContent {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("UnknownMessageContent")
            .field("content_field_count", &self.content.len())
            .field("has_common_metadata", &(self.metadata != MessageCommonMetadata::default()))
            .finish()
    }
}

impl UnknownMessageContent {
    /// Constructs unknown content without common metadata.
    ///
    /// At least one opaque field is required. Known message fields are
    /// rejected because they have separate typed owners.
    pub fn try_new(content: Map<String, Value>) -> Result<Self, &'static str> {
        if content.is_empty() {
            return Err("unknown message content must not be empty");
        }
        if content.keys().any(|key| is_known_message_field(key)) {
            return Err("unknown message content cannot contain a known message field");
        }
        Ok(Self { content, metadata: MessageCommonMetadata::default() })
    }

    /// Returns the retained opaque content fields.
    #[must_use]
    pub fn content(&self) -> &Map<String, Value> {
        &self.content
    }

    /// Returns typed common metadata accompanying the unknown content.
    #[must_use]
    pub fn common_metadata(&self) -> &MessageCommonMetadata {
        &self.metadata
    }
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageCommon {
    /// Signature of the post author for messages in channels, or the custom
    /// title of an anonymous group administrator.
    pub author_signature: Option<String>,

    /// The number of Telegram Stars that were paid by the sender of the message
    /// to send it
    pub paid_star_count: Option<u32>,

    /// Unique identifier of the message effect added to the message
    pub effect_id: Option<EffectId>,

    /// Information about the original message for forwarded messages
    pub forward_origin: Option<MessageOrigin>,

    /// For replies, the original message. Note that the Message object in this
    /// field will not contain further `reply_to_message` fields even if it
    /// itself is a reply.
    pub reply_to_message: Option<Box<Message>>,

    /// Information about the message that is being replied to, which may come
    /// from another chat or forum topic
    pub external_reply: Option<ExternalReplyInfo>,

    /// For replies that quote part of the original message, the quoted part of
    /// the message
    pub quote: Option<TextQuote>,

    /// For replies to a story, the original story
    pub reply_to_story: Option<Story>,

    /// Identifier of the specific checklist task that is being replied to
    pub reply_to_checklist_task_id: Option<ChecklistTaskId>,

    /// Persistent identifier of the specific poll option that is being replied
    /// to.
    pub reply_to_poll_option_id: Option<String>,

    /// Unique identifier for a guest query.
    pub guest_query_id: Option<String>,

    /// For a message sent by a guest bot, this is the user whose original
    /// message triggered the bot's response.
    pub guest_bot_caller_user: Option<User>,

    /// For a message sent by a guest bot, this is the chat whose original
    /// message triggered the bot's response.
    pub guest_bot_caller_chat: Option<Chat>,

    /// If the sender of the message boosted the chat, the number of boosts
    /// added by the user
    pub sender_boost_count: Option<u16>,

    /// Date the message was last edited in Unix time.
    #[serde(default, with = "crate::types::serde_opt_date_from_unix_timestamp")]
    #[cfg_attr(test, schemars(with = "Option<i64>"))]
    pub edit_date: Option<DateTime<Utc>>,

    #[serde(flatten)]
    pub media_kind: MediaKind,

    /// Inline keyboard attached to the message. `login_url` buttons are
    /// represented as ordinary `url` buttons.
    pub reply_markup: Option<InlineKeyboardMarkup>,

    /// `true`, if the message is a channel post that was automatically
    /// forwarded to the connected discussion group.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_automatic_forward: bool,

    /// `true`, if the message can't be forwarded.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_protected_content: bool,

    /// `true`, if the message was sent by an implicit action, for example, as
    /// an away or a greeting business message, or as a scheduled message
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_from_offline: bool,

    /// Unique identifier of the business connection from which the message was
    /// received. If non-empty, the message belongs to a chat of the
    /// corresponding business account that is independent from any potential
    /// bot chat which might share the same identifier.
    pub business_connection_id: Option<BusinessConnectionId>,

    /// Extra top-level fields on a common message, retained as opaque JSON.
    ///
    /// This does not capture nested media, service-message, or header fields.
    #[serde(default, flatten)]
    pub api_kwargs: MessageApiKwargs,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageNewChatMembers {
    /// New members that were added to the group or supergroup and
    /// information about them (the bot itself may be one of these
    /// members).
    pub new_chat_members: Vec<User>,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageLeftChatMember {
    /// A member was removed from the group, information about them (this
    /// member may be the bot itself).
    pub left_chat_member: User,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageNewChatTitle {
    /// A chat title was changed to this value.
    pub new_chat_title: String,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageNewChatPhoto {
    /// A chat photo was change to this value.
    pub new_chat_photo: Vec<PhotoSize>,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageDeleteChatPhoto {
    /// Service message: the chat photo was deleted.
    pub delete_chat_photo: True,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageGroupChatCreated {
    /// Service message: the group has been created.
    pub group_chat_created: True,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageSupergroupChatCreated {
    /// Service message: the supergroup has been created. This field can‘t
    /// be received in a message coming through updates, because bot can’t
    /// be a member of a supergroup when it is created. It can only be
    /// found in `reply_to_message` if someone replies to a very first
    /// message in a directly created supergroup.
    pub supergroup_chat_created: True,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageChannelChatCreated {
    /// Service message: the channel has been created. This field can‘t be
    /// received in a message coming through updates, because bot can’t be
    /// a member of a channel when it is created. It can only be found in
    /// `reply_to_message` if someone replies to a very first message in a
    /// channel.
    pub channel_chat_created: True,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageMessageAutoDeleteTimerChanged {
    /// Service message: auto-delete timer settings changed in the chat.
    pub message_auto_delete_timer_changed: MessageAutoDeleteTimerChanged,
}

/// Represents group migration to a supergroup or a supergroup migration from a
/// group.
///
/// Note that bot receives **both** updates. For example: a group with id `0`
/// migrates to a supergroup with id `1` bots in that group will receive 2
/// updates:
/// - `message.chat.id = 0`, `message.chat_migration() = ChatMigration::To {
///   chat_id: 1 }`
/// - `message.chat.id = 1`, `message.chat_migration() = ChatMigration::From {
///   chat_id: 0 }`
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum ChatMigration {
    /// The group has been migrated to a supergroup with the specified
    /// identifier `chat_id`.
    To {
        #[serde(rename = "migrate_to_chat_id")]
        chat_id: ChatId,
    },

    /// The supergroup has been migrated from a group with the specified
    /// identifier `chat_id`.
    From {
        #[serde(rename = "migrate_from_chat_id")]
        chat_id: ChatId,
    },
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessagePinned {
    /// Specified message was pinned. Note that the Message object in this
    /// field will not contain further `reply_to_message` fields even if it
    /// is itself a reply.
    #[serde(rename = "pinned_message")]
    pub pinned: Box<MaybeInaccessibleMessage>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageChatShared {
    /// A chat was shared with the bot.
    pub chat_shared: ChatShared,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageUsersShared {
    /// Users were shared with the bot
    pub users_shared: UsersShared,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageInvoice {
    /// Message is an invoice for a [payment], information about the
    /// invoice. [More about payments »].
    ///
    /// [payment]: https://core.telegram.org/bots/api#payments
    /// [More about payments »]: https://core.telegram.org/bots/api#payments
    pub invoice: Invoice,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageRefundedPayment {
    /// Message is a service message about a successful payment, information
    /// about the payment. [More about payments »].
    ///
    /// [More about payments »]: https://core.telegram.org/bots/api#payments
    pub refunded_payment: RefundedPayment,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageSuccessfulPayment {
    /// Message is a service message about a successful payment,
    /// information about the payment. [More about payments »].
    ///
    /// [More about payments »]: https://core.telegram.org/bots/api#payments
    pub successful_payment: SuccessfulPayment,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageConnectedWebsite {
    /// The domain name of the website on which the user has logged in.
    /// [More about Telegram Login »].
    ///
    /// [More about Telegram Login »]: https://core.telegram.org/widgets/login
    pub connected_website: String,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessagePassportData {
    /// Telegram Passport data.
    pub passport_data: PassportData,
}

/// The recognized content kind selected by its explicit top-level field.
///
/// The documented `animation`/`document`, `venue`/`location`, and
/// `live_photo`/`photo` compatibility pairs select the canonical content
/// member; other combinations of multiple media fields are rejected during
/// deserialization.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum MediaKind {
    // Note:
    // - `Venue` must be in front of `Location`
    // - `Animation` must be in front of `Document`
    //
    // This is needed so serde doesn't parse `Venue` as `Location` or
    // `Animation` as `Document` (for backward compatability telegram duplicates
    // some fields)
    //
    // See <https://github.com/teloxide/teloxide/issues/481>
    Animation(MediaAnimation),
    Audio(MediaAudio),
    Contact(MediaContact),
    Document(MediaDocument),
    PaidMedia(MediaPaid),
    Game(MediaGame),
    Venue(MediaVenue),
    Location(MediaLocation),
    Photo(MediaPhoto),
    LivePhoto(MediaLivePhoto),
    RichMessage(MediaRichMessage),
    Widget(MediaWidget),
    Poll(MediaPoll),
    Checklist(MediaChecklist),
    Sticker(MediaSticker),
    Story(MediaStory),
    Text(MediaText),
    Video(MediaVideo),
    VideoNote(MediaVideoNote),
    Voice(MediaVoice),
    Migration(ChatMigration),
}

impl<'de> Deserialize<'de> for MediaKind {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let UniqueJsonValue(value) = UniqueJsonValue::deserialize(deserializer)?;
        let kind = classify_media_kind(&value)
            .map_err(de::Error::custom)?
            .ok_or_else(|| de::Error::custom("message content is missing a media discriminator"))?;

        match kind {
            MessageMediaKind::Animation => serde_json::from_value::<MediaAnimation>(value)
                .map(Self::Animation)
                .map_err(de::Error::custom),
            MessageMediaKind::Audio => serde_json::from_value::<MediaAudio>(value)
                .map(Self::Audio)
                .map_err(de::Error::custom),
            MessageMediaKind::Contact => serde_json::from_value::<MediaContact>(value)
                .map(Self::Contact)
                .map_err(de::Error::custom),
            MessageMediaKind::Document => serde_json::from_value::<MediaDocument>(value)
                .map(Self::Document)
                .map_err(de::Error::custom),
            MessageMediaKind::PaidMedia => serde_json::from_value::<MediaPaid>(value)
                .map(Self::PaidMedia)
                .map_err(de::Error::custom),
            MessageMediaKind::Game => serde_json::from_value::<MediaGame>(value)
                .map(Self::Game)
                .map_err(de::Error::custom),
            MessageMediaKind::Venue => serde_json::from_value::<MediaVenue>(value)
                .map(Self::Venue)
                .map_err(de::Error::custom),
            MessageMediaKind::Location => serde_json::from_value::<MediaLocation>(value)
                .map(Self::Location)
                .map_err(de::Error::custom),
            MessageMediaKind::Photo => serde_json::from_value::<MediaPhoto>(value)
                .map(Self::Photo)
                .map_err(de::Error::custom),
            MessageMediaKind::LivePhoto => serde_json::from_value::<MediaLivePhoto>(value)
                .map(Self::LivePhoto)
                .map_err(de::Error::custom),
            MessageMediaKind::RichMessage => serde_json::from_value::<MediaRichMessage>(value)
                .map(Self::RichMessage)
                .map_err(de::Error::custom),
            MessageMediaKind::Widget => serde_json::from_value::<MediaWidget>(value)
                .map(Self::Widget)
                .map_err(de::Error::custom),
            MessageMediaKind::Poll => serde_json::from_value::<MediaPoll>(value)
                .map(Self::Poll)
                .map_err(de::Error::custom),
            MessageMediaKind::Checklist => serde_json::from_value::<MediaChecklist>(value)
                .map(Self::Checklist)
                .map_err(de::Error::custom),
            MessageMediaKind::Sticker => serde_json::from_value::<MediaSticker>(value)
                .map(Self::Sticker)
                .map_err(de::Error::custom),
            MessageMediaKind::Story => serde_json::from_value::<MediaStory>(value)
                .map(Self::Story)
                .map_err(de::Error::custom),
            MessageMediaKind::Text => serde_json::from_value::<MediaText>(value)
                .map(Self::Text)
                .map_err(de::Error::custom),
            MessageMediaKind::Video => serde_json::from_value::<MediaVideo>(value)
                .map(Self::Video)
                .map_err(de::Error::custom),
            MessageMediaKind::VideoNote => serde_json::from_value::<MediaVideoNote>(value)
                .map(Self::VideoNote)
                .map_err(de::Error::custom),
            MessageMediaKind::Voice => serde_json::from_value::<MediaVoice>(value)
                .map(Self::Voice)
                .map_err(de::Error::custom),
            MessageMediaKind::MigrationTo | MessageMediaKind::MigrationFrom => {
                serde_json::from_value::<ChatMigration>(value)
                    .map(Self::Migration)
                    .map_err(de::Error::custom)
            }
        }
    }
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MediaAnimation {
    /// Message is an animation, information about the animation. For
    /// backward compatibility, when this field is set, the document field
    /// will also be set.
    pub animation: Animation,

    /// Caption for the animation, 0-1024 characters.
    pub caption: Option<String>,

    /// For messages with a caption, special entities like usernames, URLs,
    /// bot commands, etc. that appear in the caption.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub caption_entities: Vec<MessageEntity>,

    /// `true`, if the caption must be shown above the message media.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub show_caption_above_media: bool,

    /// `true`, if the message media is covered by a spoiler animation.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_media_spoiler: bool,
    // Note: for backward compatibility telegram also sends `document` field, but we ignore it
}

/// The unique identifier of a media message group the message belongs to.
#[derive(
    Default,
    Clone,
    Debug,
    derive_more::Display,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    From
)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(transparent)]
#[from(&'static str, String)]
pub struct MediaGroupId(pub String);

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MediaAudio {
    /// Message is an audio file, information about the file.
    pub audio: Audio,

    /// Caption for the audio, 0-1024 characters.
    pub caption: Option<String>,

    /// For messages with a caption, special entities like usernames, URLs,
    /// bot commands, etc. that appear in the caption.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub caption_entities: Vec<MessageEntity>,

    /// The unique identifier of a media message group this message belongs
    /// to.
    pub media_group_id: Option<MediaGroupId>,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MediaContact {
    /// Message is a shared contact, information about the contact.
    pub contact: Contact,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MediaDocument {
    /// Message is a general file, information about the file.
    pub document: Document,

    /// Caption for the document, 0-1024 characters.
    pub caption: Option<String>,

    /// For messages with a caption, special entities like usernames, URLs,
    /// bot commands, etc. that appear in the caption.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub caption_entities: Vec<MessageEntity>,

    /// The unique identifier of a media message group this message belongs
    /// to.
    pub media_group_id: Option<MediaGroupId>,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MediaPaid {
    /// Message contains paid media; information about the paid media.
    pub paid_media: PaidMediaInfo,

    /// Caption for the paid media, 0-1024 characters.
    pub caption: Option<String>,

    /// For messages with a caption, special entities like usernames, URLs,
    /// bot commands, etc. that appear in the caption.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub caption_entities: Vec<MessageEntity>,

    /// `true`, if the caption must be shown above the paid media.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub show_caption_above_media: bool,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MediaGame {
    /// Message is a game, information about the game. [More
    /// about games »].
    ///
    /// [More about games »]: https://core.telegram.org/bots/api#games
    pub game: Game,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MediaLocation {
    /// Message is a shared location, information about the location.
    pub location: Location,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MediaPhoto {
    /// Message is a photo, available sizes of the photo.
    pub photo: Vec<PhotoSize>,

    /// Caption for the photo, 0-1024 characters.
    pub caption: Option<String>,

    /// For messages with a caption, special entities like usernames, URLs,
    /// bot commands, etc. that appear in the caption.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub caption_entities: Vec<MessageEntity>,

    /// `true`, if the caption must be shown above the message media.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub show_caption_above_media: bool,

    /// `true`, if the message media is covered by a spoiler animation.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_media_spoiler: bool,

    /// The unique identifier of a media message group this message belongs
    /// to.
    pub media_group_id: Option<MediaGroupId>,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MediaLivePhoto {
    /// Message is a live photo.
    pub live_photo: LivePhoto,

    /// Available sizes of the corresponding static photo. This top-level
    /// compatibility field is also set when a message contains a live photo.
    pub photo: Option<Vec<PhotoSize>>,

    /// Caption for the live photo, 0-1024 characters.
    pub caption: Option<String>,

    /// For messages with a caption, special entities like usernames, URLs,
    /// bot commands, etc. that appear in the caption.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub caption_entities: Vec<MessageEntity>,

    /// The unique identifier of a media message group this message belongs to.
    pub media_group_id: Option<MediaGroupId>,

    /// `true`, if the caption must be shown above the message media.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub show_caption_above_media: bool,

    /// `true`, if the message media is covered by a spoiler animation.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_media_spoiler: bool,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MediaRichMessage {
    /// Message contains rich content.
    pub rich_message: RichMessage,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MediaPoll {
    /// Message is a native poll, information about the poll.
    pub poll: Poll,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MediaChecklist {
    /// Message is a checklist, information about the checklist.
    pub checklist: Checklist,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MediaSticker {
    /// Message is a sticker, information about the sticker.
    pub sticker: Sticker,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MediaStory {
    /// Message is a forwarded story
    pub story: Story,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MediaText {
    /// For text messages, the actual UTF-8 text of the message, 0-4096
    /// characters.
    pub text: String,

    /// For text messages, special entities like usernames, URLs, bot
    /// commands, etc. that appear in the text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entities: Vec<MessageEntity>,

    /// Options used for link preview generation for the message, if it is a
    /// text message and link preview options were changed
    pub link_preview_options: Option<LinkPreviewOptions>,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MediaVideo {
    /// Message is a video, information about the video.
    pub video: Video,

    /// Caption for the video, 0-1024 characters.
    pub caption: Option<String>,

    /// For messages with a caption, special entities like usernames, URLs,
    /// bot commands, etc. that appear in the caption.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub caption_entities: Vec<MessageEntity>,

    /// `true`, if the caption must be shown above the message media.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub show_caption_above_media: bool,

    /// `true`, if the message media is covered by a spoiler animation.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_media_spoiler: bool,

    /// The unique identifier of a media message group this message belongs
    /// to.
    pub media_group_id: Option<MediaGroupId>,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MediaVideoNote {
    /// Message is a [video note], information about the video message.
    ///
    /// [video note]: https://telegram.org/blog/video-messages-and-telescope
    pub video_note: VideoNote,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MediaVoice {
    /// Message is a voice message, information about the file.
    pub voice: Voice,

    /// Caption for the voice, 0-1024 characters.
    pub caption: Option<String>,

    /// For messages with a caption, special entities like usernames, URLs,
    /// bot commands, etc. that appear in the caption.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub caption_entities: Vec<MessageEntity>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MediaVenue {
    /// Message is a venue, information about the venue.
    pub venue: Venue,
    // Note: for backward compatibility telegram also sends `location` field, but we ignore it
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageDice {
    /// Message is a dice with random value from 1 to 6.
    pub dice: Dice,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageProximityAlertTriggered {
    /// Service message. A user in the chat triggered another user's proximity
    /// alert while sharing Live Location.
    pub proximity_alert_triggered: ProximityAlertTriggered,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageChatBoostAdded {
    /// Service message. User boosted the chat.
    pub boost_added: ChatBoostAdded,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageChatBackground {
    /// Service message. Chat background set.
    pub chat_background_set: ChatBackground,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageChecklistTasksDone {
    /// Service message: some tasks in a checklist were marked as done or not
    /// done.
    pub checklist_tasks_done: ChecklistTasksDone,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageChecklistTasksAdded {
    /// Service message: tasks were added to a checklist.
    pub checklist_tasks_added: ChecklistTasksAdded,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageCommunityChatAdded {
    /// Service message payload for a chat added to a community.
    pub community_chat_added: CommunityChatAdded,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageCommunityChatJoined {
    pub community_chat_joined: CommunityChatJoined,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageCommunityChatRemoved {
    /// Service message payload for a chat removed from a community.
    pub community_chat_removed: CommunityChatRemoved,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageDirectMessagePriceChanged {
    /// Service message: the price for paid messages in the corresponding direct
    /// messages chat of a channel has changed.
    pub direct_message_price_changed: DirectMessagePriceChanged,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageWriteAccessAllowed {
    /// Service message: the user allowed the bot added to the attachment menu
    /// to write messages.
    pub write_access_allowed: WriteAccessAllowed,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageForumTopicCreated {
    /// Service message: forum topic created.
    pub forum_topic_created: ForumTopicCreated,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageForumTopicEdited {
    /// Service message: forum topic edited.
    pub forum_topic_edited: ForumTopicEdited,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageForumTopicClosed {
    /// Service message: forum topic closed.
    pub forum_topic_closed: ForumTopicClosed,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageForumTopicReopened {
    /// Service message: forum topic reopened.
    pub forum_topic_reopened: ForumTopicReopened,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageGeneralForumTopicHidden {
    /// Service message: the 'General' forum topic hidden.
    pub general_forum_topic_hidden: GeneralForumTopicHidden,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageGeneralForumTopicUnhidden {
    /// Service message: the 'General' forum topic unhidden.
    pub general_forum_topic_unhidden: GeneralForumTopicUnhidden,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageGiveaway {
    /// Message is giveaway, information about a scheduled giveaway. [More about
    /// giveaways »]
    ///
    /// [More about giveaways »]: https://core.telegram.org/api#giveaways-amp-gifts
    pub giveaway: Giveaway,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageGiveawayCompleted {
    /// Service message: a 'Giveaway' completed. [More about giveaways
    /// »]
    ///
    /// [More about giveaways »]: https://core.telegram.org/api#giveaways-amp-gifts
    pub giveaway_completed: GiveawayCompleted,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageGiveawayCreated {
    /// Service message: a scheduled 'Giveaway' created. [More about giveaways
    /// »]
    ///
    /// [More about giveaways »]: https://core.telegram.org/api#giveaways-amp-gifts
    pub giveaway_created: GiveawayCreated,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageGiveawayWinners {
    /// Message is giveaway winners, information about the completion of a
    /// giveaway with public winners. [More about giveaways »]
    ///
    /// [More about giveaways »]: https://core.telegram.org/api#giveaways-amp-gifts
    pub giveaway_winners: GiveawayWinners,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessagePaidMessagePriceChanged {
    /// Service message: the price for paid messages has changed in the chat
    pub paid_message_price_changed: PaidMessagePriceChanged,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageSuggestedPostApproved {
    /// Service message: a suggested post was approved
    pub suggested_post_approved: SuggestedPostApproved,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageSuggestedPostApprovalFailed {
    /// Service message: approval of a suggested post has failed
    pub suggested_post_approval_failed: SuggestedPostApprovalFailed,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageSuggestedPostDeclined {
    /// Service message: a suggested post was declined
    pub suggested_post_declined: SuggestedPostDeclined,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageSuggestedPostPaid {
    /// Service message: payment for a suggested post was received
    pub suggested_post_paid: SuggestedPostPaid,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageSuggestedPostRefunded {
    /// Service message: payment for a suggested post was refunded
    pub suggested_post_refunded: SuggestedPostRefunded,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageGiftInfo {
    /// Service message: a regular gift was sent or received
    pub gift: GiftInfo,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageGiftUpgradeSent {
    /// Service message: upgrade of a gift was purchased after the gift was sent
    pub gift_upgrade_sent: GiftInfo,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageChatOwnerLeft {
    /// Service message: chat owner has left.
    pub chat_owner_left: ChatOwnerLeft,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageChatOwnerChanged {
    /// Service message: chat owner has changed.
    pub chat_owner_changed: ChatOwnerChanged,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageManagedBotCreated {
    /// Service message: user created a bot that will be managed by the current
    /// bot.
    pub managed_bot_created: ManagedBotCreated,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessagePollOptionAdded {
    /// Service message: answer option was added to a poll.
    pub poll_option_added: PollOptionAdded,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessagePollOptionDeleted {
    /// Service message: answer option was deleted from a poll.
    pub poll_option_deleted: PollOptionDeleted,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageUniqueGiftInfo {
    /// Service message: a unique gift was sent or received
    pub unique_gift: UniqueGiftInfo,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageVideoChatScheduled {
    /// Service message: video chat scheduled
    pub video_chat_scheduled: VideoChatScheduled,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageVideoChatStarted {
    /// Service message: video chat started.
    pub video_chat_started: VideoChatStarted,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageVideoChatEnded {
    /// Service message: video chat ended.
    pub video_chat_ended: VideoChatEnded,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageVideoChatParticipantsInvited {
    /// Service message: new participants invited to a video chat.
    pub video_chat_participants_invited: VideoChatParticipantsInvited,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageWebAppData {
    /// Service message: data sent by a Web App.
    pub web_app_data: WebAppData,
}

mod getters {
    use chrono::{DateTime, Utc};
    use std::ops::Deref;

    use crate::types::{
        self, message::MessageKind::*, BusinessConnectionId, Chat, ChatId, ChatMigration, EffectId,
        ExternalReplyInfo, LinkPreviewOptions, MaybeInaccessibleMessage, MediaAnimation,
        MediaAudio, MediaChecklist, MediaContact, MediaDocument, MediaGame, MediaKind,
        MediaLivePhoto, MediaLocation, MediaPaid, MediaPhoto, MediaPoll, MediaSticker, MediaStory,
        MediaText, MediaVenue, MediaVideo, MediaVideoNote, MediaVoice, MediaWidget, Message,
        MessageChannelChatCreated, MessageChatShared, MessageChecklistTasksAdded,
        MessageChecklistTasksDone, MessageCommon, MessageCommunityChatAdded,
        MessageCommunityChatRemoved, MessageConnectedWebsite, MessageDeleteChatPhoto, MessageDice,
        MessageDirectMessagePriceChanged, MessageEntity, MessageGroupChatCreated, MessageId,
        MessageInvoice, MessageLeftChatMember, MessageNewChatMembers, MessageNewChatPhoto,
        MessageNewChatTitle, MessageOrigin, MessagePassportData, MessagePinned,
        MessageProximityAlertTriggered, MessageSuccessfulPayment,
        MessageSuggestedPostApprovalFailed, MessageSuggestedPostApproved,
        MessageSuggestedPostDeclined, MessageSuggestedPostPaid, MessageSuggestedPostRefunded,
        MessageSupergroupChatCreated, MessageUsersShared, MessageVideoChatParticipantsInvited,
        PhotoSize, Story, TextQuote, User,
    };

    use super::{
        MediaGroupId, MessageChatBackground, MessageChatBoostAdded, MessageCommunityChatJoined,
        MessageForumTopicClosed, MessageForumTopicCreated, MessageForumTopicEdited,
        MessageForumTopicReopened, MessageGeneralForumTopicHidden,
        MessageGeneralForumTopicUnhidden, MessageGiftInfo, MessageGiveaway,
        MessageGiveawayCompleted, MessageGiveawayCreated, MessageGiveawayWinners,
        MessageMessageAutoDeleteTimerChanged, MessagePaidMessagePriceChanged,
        MessageUniqueGiftInfo, MessageVideoChatEnded, MessageVideoChatScheduled,
        MessageVideoChatStarted, MessageWebAppData, MessageWriteAccessAllowed,
    };

    /// Getters for [Message] fields from [telegram docs].
    ///
    /// [Message]: crate::types::Message
    /// [telegram docs]: https://core.telegram.org/bots/api#message
    impl Message {
        /// Returns the user who sent the message.
        #[deprecated(since = "0.13.0", note = "use `.from` field instead")]
        #[must_use]
        pub fn from(&self) -> Option<&User> {
            self.from.as_ref()
        }

        #[must_use]
        pub fn author_signature(&self) -> Option<&str> {
            match &self.kind {
                Common(MessageCommon { author_signature, .. }) => author_signature.as_deref(),
                Unknown(content) => content.metadata.author_signature.as_deref(),
                _ => None,
            }
        }

        #[must_use]
        pub fn effect_id(&self) -> Option<&EffectId> {
            match &self.kind {
                Common(MessageCommon { effect_id, .. }) => effect_id.as_ref(),
                Unknown(content) => content.metadata.effect_id.as_ref(),
                _ => None,
            }
        }

        #[deprecated(since = "0.13.0", note = "use `.sender_chat` field instead")]
        #[must_use]
        pub fn sender_chat(&self) -> Option<&Chat> {
            self.sender_chat.as_ref()
        }

        #[must_use]
        pub fn forward_origin(&self) -> Option<&MessageOrigin> {
            match &self.kind {
                Common(MessageCommon { forward_origin, .. }) => forward_origin.as_ref(),
                Unknown(content) => content.metadata.forward_origin.as_ref(),
                _ => None,
            }
        }

        #[must_use]
        pub fn quote(&self) -> Option<&TextQuote> {
            match &self.kind {
                Common(MessageCommon { quote, .. }) => quote.as_ref(),
                Unknown(content) => content.metadata.quote.as_ref(),
                _ => None,
            }
        }

        #[must_use]
        pub fn reply_to_story(&self) -> Option<&Story> {
            match &self.kind {
                Common(MessageCommon { reply_to_story, .. }) => reply_to_story.as_ref(),
                Unknown(content) => content.metadata.reply_to_story.as_ref(),
                _ => None,
            }
        }

        #[must_use]
        pub fn sender_boost_count(&self) -> Option<u16> {
            match &self.kind {
                Common(MessageCommon { sender_boost_count, .. }) => *sender_boost_count,
                Unknown(content) => content.metadata.sender_boost_count,
                _ => None,
            }
        }

        #[must_use]
        pub fn forward_date(&self) -> Option<DateTime<Utc>> {
            self.forward_origin().map(|f| f.date())
        }

        #[must_use]
        pub fn forward_from_user(&self) -> Option<&User> {
            self.forward_origin().and_then(|origin| match origin {
                MessageOrigin::User { sender_user, .. } => Some(sender_user),
                _ => None,
            })
        }

        #[must_use]
        pub fn forward_from_chat(&self) -> Option<&Chat> {
            self.forward_origin().and_then(|origin| match origin {
                MessageOrigin::Chat { sender_chat, .. } => Some(sender_chat),
                _ => None,
            })
        }

        #[must_use]
        pub fn forward_from_sender_name(&self) -> Option<&str> {
            self.forward_origin().and_then(|origin| match origin {
                MessageOrigin::HiddenUser { sender_user_name, .. } => {
                    Some(sender_user_name.as_str())
                }
                _ => None,
            })
        }

        #[must_use]
        pub fn forward_from_message_id(&self) -> Option<MessageId> {
            self.forward_origin().and_then(|origin| match origin {
                MessageOrigin::Channel { message_id, .. } => Some(*message_id),
                _ => None,
            })
        }

        #[must_use]
        pub fn forward_author_signature(&self) -> Option<&str> {
            self.forward_origin().and_then(|origin| match origin {
                MessageOrigin::Chat { author_signature, .. } => {
                    author_signature.as_ref().map(|a| a.as_str())
                }
                MessageOrigin::Channel { author_signature, .. } => {
                    author_signature.as_ref().map(|a| a.as_str())
                }
                _ => None,
            })
        }

        #[must_use]
        pub fn reply_to_message(&self) -> Option<&Message> {
            match &self.kind {
                Common(common) => common.reply_to_message.as_deref(),
                Unknown(content) => content.metadata.reply_to_message.as_deref(),
                _ => None,
            }
        }

        /// Consuming counterpart of
        /// [`reply_to_message`](Self::reply_to_message):
        /// moves the replied message out of this owned message instead of
        /// cloning it. Used by the dispatcher's filter projections, which
        /// receive an owned clone from dependency injection.
        #[doc(hidden)]
        #[must_use]
        pub fn into_reply_to_message(self) -> Option<Message> {
            match self.kind {
                Common(mut common) => common.reply_to_message.take().map(|reply| *reply),
                Unknown(mut content) => {
                    content.metadata.reply_to_message.take().map(|reply| *reply)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn edit_date(&self) -> Option<&DateTime<Utc>> {
            match &self.kind {
                Common(MessageCommon { edit_date, .. }) => edit_date.as_ref(),
                Unknown(content) => content.metadata.edit_date.as_ref(),
                _ => None,
            }
        }

        #[must_use]
        pub fn media_group_id(&self) -> Option<&MediaGroupId> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::Video(MediaVideo { media_group_id, .. }),
                    ..
                })
                | Common(MessageCommon {
                    media_kind: MediaKind::Photo(MediaPhoto { media_group_id, .. }),
                    ..
                })
                | Common(MessageCommon {
                    media_kind: MediaKind::LivePhoto(MediaLivePhoto { media_group_id, .. }),
                    ..
                })
                | Common(MessageCommon {
                    media_kind: MediaKind::Document(MediaDocument { media_group_id, .. }),
                    ..
                })
                | Common(MessageCommon {
                    media_kind: MediaKind::Audio(MediaAudio { media_group_id, .. }),
                    ..
                }) => media_group_id.as_ref(),
                _ => None,
            }
        }

        #[must_use]
        pub fn text(&self) -> Option<&str> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::Text(MediaText { text, .. }),
                    ..
                }) => Some(text),
                _ => None,
            }
        }

        /// Returns message entities that represent text formatting.
        ///
        /// **Note:** you probably want to use [`parse_entities`] instead.
        ///
        /// This function returns `Some(entities)` for **text messages** and
        /// `None` for all other kinds of messages (including photos with
        /// captions).
        ///
        /// See also: [`caption_entities`].
        ///
        /// [`parse_entities`]: Message::parse_entities
        /// [`caption_entities`]: Message::caption_entities
        #[must_use]
        pub fn entities(&self) -> Option<&[MessageEntity]> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::Text(MediaText { entities, .. }),
                    ..
                }) => Some(entities),
                _ => None,
            }
        }

        #[must_use]
        pub fn link_preview_options(&self) -> Option<&LinkPreviewOptions> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::Text(MediaText { link_preview_options, .. }),
                    ..
                }) => link_preview_options.as_ref(),
                _ => None,
            }
        }

        /// Returns message entities that represent text formatting.
        ///
        /// **Note:** you probably want to use [`parse_caption_entities`]
        /// instead.
        ///
        /// This function returns `Some(entities)` for **media messages** and
        /// `None` for all other kinds of messages (including text messages).
        ///
        /// See also: [`entities`].
        ///
        /// [`parse_caption_entities`]: Message::parse_caption_entities
        /// [`entities`]: Message::entities
        #[must_use]
        pub fn caption_entities(&self) -> Option<&[MessageEntity]> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::Animation(MediaAnimation { caption_entities, .. }),
                    ..
                })
                | Common(MessageCommon {
                    media_kind: MediaKind::Audio(MediaAudio { caption_entities, .. }),
                    ..
                })
                | Common(MessageCommon {
                    media_kind: MediaKind::Document(MediaDocument { caption_entities, .. }),
                    ..
                })
                | Common(MessageCommon {
                    media_kind: MediaKind::PaidMedia(MediaPaid { caption_entities, .. }),
                    ..
                })
                | Common(MessageCommon {
                    media_kind: MediaKind::Photo(MediaPhoto { caption_entities, .. }),
                    ..
                })
                | Common(MessageCommon {
                    media_kind: MediaKind::LivePhoto(MediaLivePhoto { caption_entities, .. }),
                    ..
                })
                | Common(MessageCommon {
                    media_kind: MediaKind::Video(MediaVideo { caption_entities, .. }),
                    ..
                })
                | Common(MessageCommon {
                    media_kind: MediaKind::Widget(MediaWidget { caption_entities, .. }),
                    ..
                })
                | Common(MessageCommon {
                    media_kind: MediaKind::Voice(MediaVoice { caption_entities, .. }),
                    ..
                }) => Some(caption_entities),
                _ => None,
            }
        }

        /// Returns `true` if the caption must be shown above the message media.
        ///
        /// Getter for [`MediaAnimation::show_caption_above_media`],
        /// [`MediaLivePhoto::show_caption_above_media`],
        /// [`MediaPaid::show_caption_above_media`],
        /// [`MediaPhoto::show_caption_above_media`],
        /// [`MediaVideo::show_caption_above_media`] and
        /// [`MediaWidget::show_caption_above_media`].
        #[must_use]
        pub fn show_caption_above_media(&self) -> bool {
            self.common()
                .map(|m| match m.media_kind {
                    MediaKind::Animation(MediaAnimation { show_caption_above_media, .. })
                    | MediaKind::LivePhoto(MediaLivePhoto { show_caption_above_media, .. })
                    | MediaKind::PaidMedia(MediaPaid { show_caption_above_media, .. })
                    | MediaKind::Photo(MediaPhoto { show_caption_above_media, .. })
                    | MediaKind::Widget(MediaWidget { show_caption_above_media, .. })
                    | MediaKind::Video(MediaVideo { show_caption_above_media, .. }) => {
                        show_caption_above_media
                    }
                    MediaKind::Audio(_)
                    | MediaKind::Contact(_)
                    | MediaKind::Document(_)
                    | MediaKind::Game(_)
                    | MediaKind::Venue(_)
                    | MediaKind::Location(_)
                    | MediaKind::RichMessage(_)
                    | MediaKind::Poll(_)
                    | MediaKind::Checklist(_)
                    | MediaKind::Sticker(_)
                    | MediaKind::Story(_)
                    | MediaKind::Text(_)
                    | MediaKind::VideoNote(_)
                    | MediaKind::Voice(_)
                    | MediaKind::Migration(_) => false,
                })
                .unwrap_or(false)
        }

        /// Returns `true` if the message media is covered by a spoiler
        /// animation.
        ///
        /// Getter for [`MediaAnimation::has_media_spoiler`],
        /// [`MediaLivePhoto::has_media_spoiler`],
        /// [`MediaPhoto::has_media_spoiler`] and
        /// [`MediaVideo::has_media_spoiler`].
        #[must_use]
        pub fn has_media_spoiler(&self) -> bool {
            self.common()
                .map(|m| match m.media_kind {
                    MediaKind::Animation(MediaAnimation { has_media_spoiler, .. })
                    | MediaKind::LivePhoto(MediaLivePhoto { has_media_spoiler, .. })
                    | MediaKind::Photo(MediaPhoto { has_media_spoiler, .. })
                    | MediaKind::Video(MediaVideo { has_media_spoiler, .. }) => has_media_spoiler,
                    MediaKind::Audio(_)
                    | MediaKind::Contact(_)
                    | MediaKind::Document(_)
                    | MediaKind::PaidMedia(_)
                    | MediaKind::Game(_)
                    | MediaKind::Venue(_)
                    | MediaKind::Location(_)
                    | MediaKind::Widget(_)
                    | MediaKind::RichMessage(_)
                    | MediaKind::Poll(_)
                    | MediaKind::Checklist(_)
                    | MediaKind::Sticker(_)
                    | MediaKind::Story(_)
                    | MediaKind::Text(_)
                    | MediaKind::VideoNote(_)
                    | MediaKind::Voice(_)
                    | MediaKind::Migration(_) => false,
                })
                .unwrap_or(false)
        }

        #[must_use]
        pub fn audio(&self) -> Option<&types::Audio> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::Audio(MediaAudio { audio, .. }),
                    ..
                }) => Some(audio),
                _ => None,
            }
        }

        #[must_use]
        pub fn document(&self) -> Option<&types::Document> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::Document(MediaDocument { document, .. }),
                    ..
                }) => Some(document),
                _ => None,
            }
        }

        #[must_use]
        pub fn paid_media(&self) -> Option<&types::PaidMediaInfo> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::PaidMedia(MediaPaid { paid_media, .. }),
                    ..
                }) => Some(paid_media),
                _ => None,
            }
        }

        #[must_use]
        pub fn animation(&self) -> Option<&types::Animation> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::Animation(MediaAnimation { animation, .. }),
                    ..
                }) => Some(animation),
                _ => None,
            }
        }

        #[must_use]
        pub fn game(&self) -> Option<&types::Game> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::Game(MediaGame { game, .. }),
                    ..
                }) => Some(game),
                _ => None,
            }
        }

        /// Returns the available static photo sizes.
        ///
        /// For live photos, this returns the top-level compatibility `photo`
        /// field when present, falling back to `live_photo.photo`. Therefore
        /// teloxide's `filter_photo` filter also accepts live-photo messages
        /// that contain a static photo.
        #[must_use]
        pub fn photo(&self) -> Option<&[PhotoSize]> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::Photo(MediaPhoto { photo, .. }),
                    ..
                }) => Some(photo),
                Common(MessageCommon {
                    media_kind: MediaKind::LivePhoto(MediaLivePhoto { live_photo, photo, .. }),
                    ..
                }) => photo.as_deref().or(live_photo.photo.as_deref()),
                _ => None,
            }
        }

        #[must_use]
        pub fn live_photo(&self) -> Option<&types::LivePhoto> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::LivePhoto(MediaLivePhoto { live_photo, .. }),
                    ..
                }) => Some(live_photo),
                _ => None,
            }
        }

        #[must_use]
        pub fn sticker(&self) -> Option<&types::Sticker> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::Sticker(MediaSticker { sticker, .. }),
                    ..
                }) => Some(sticker),
                _ => None,
            }
        }

        #[must_use]
        pub fn story(&self) -> Option<&types::Story> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::Story(MediaStory { story, .. }),
                    ..
                }) => Some(story),
                _ => None,
            }
        }

        #[must_use]
        pub fn video(&self) -> Option<&types::Video> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::Video(MediaVideo { video, .. }),
                    ..
                }) => Some(video),
                _ => None,
            }
        }

        #[must_use]
        pub fn voice(&self) -> Option<&types::Voice> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::Voice(MediaVoice { voice, .. }),
                    ..
                }) => Some(voice),
                _ => None,
            }
        }

        #[must_use]
        pub fn video_note(&self) -> Option<&types::VideoNote> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::VideoNote(MediaVideoNote { video_note, .. }),
                    ..
                }) => Some(video_note),
                _ => None,
            }
        }

        #[must_use]
        pub fn caption(&self) -> Option<&str> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind:
                        MediaKind::Animation(MediaAnimation { caption, .. })
                        | MediaKind::Audio(MediaAudio { caption, .. })
                        | MediaKind::Document(MediaDocument { caption, .. })
                        | MediaKind::LivePhoto(MediaLivePhoto { caption, .. })
                        | MediaKind::PaidMedia(MediaPaid { caption, .. })
                        | MediaKind::Photo(MediaPhoto { caption, .. })
                        | MediaKind::Video(MediaVideo { caption, .. })
                        | MediaKind::Voice(MediaVoice { caption, .. })
                        | MediaKind::Widget(MediaWidget { caption, .. }),
                    ..
                }) => caption.as_ref().map(Deref::deref),
                _ => None,
            }
        }

        #[must_use]
        pub fn contact(&self) -> Option<&types::Contact> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::Contact(MediaContact { contact, .. }),
                    ..
                }) => Some(contact),
                _ => None,
            }
        }

        #[must_use]
        pub fn location(&self) -> Option<&types::Location> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::Location(MediaLocation { location, .. }),
                    ..
                }) => Some(location),
                _ => None,
            }
        }

        #[must_use]
        pub fn venue(&self) -> Option<&types::Venue> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::Venue(MediaVenue { venue, .. }),
                    ..
                }) => Some(venue),
                _ => None,
            }
        }

        #[must_use]
        pub fn poll(&self) -> Option<&types::Poll> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::Poll(MediaPoll { poll, .. }),
                    ..
                }) => Some(poll),
                _ => None,
            }
        }

        #[must_use]
        pub fn checklist(&self) -> Option<&types::Checklist> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::Checklist(MediaChecklist { checklist, .. }),
                    ..
                }) => Some(checklist),
                _ => None,
            }
        }

        #[must_use]
        pub fn new_chat_members(&self) -> Option<&[User]> {
            match &self.kind {
                NewChatMembers(MessageNewChatMembers { new_chat_members }) => {
                    Some(new_chat_members.as_ref())
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn left_chat_member(&self) -> Option<&User> {
            match &self.kind {
                LeftChatMember(MessageLeftChatMember { left_chat_member }) => {
                    Some(left_chat_member)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn new_chat_title(&self) -> Option<&str> {
            match &self.kind {
                NewChatTitle(MessageNewChatTitle { new_chat_title }) => Some(new_chat_title),
                _ => None,
            }
        }

        #[must_use]
        pub fn new_chat_photo(&self) -> Option<&[PhotoSize]> {
            match &self.kind {
                NewChatPhoto(MessageNewChatPhoto { new_chat_photo }) => Some(new_chat_photo),
                _ => None,
            }
        }

        /// Returns `true` if the incoming [`Message`] contains the
        /// `delete_chat_photo` Service message.
        ///
        /// [More on this](https://core.telegram.org/bots/api#message)
        #[must_use]
        pub fn is_delete_chat_photo(&self) -> bool {
            matches!(&self.kind, DeleteChatPhoto(..))
        }

        #[must_use]
        pub fn delete_chat_photo(&self) -> Option<&MessageDeleteChatPhoto> {
            match &self.kind {
                DeleteChatPhoto(message_delete_chat_photo) => Some(message_delete_chat_photo),
                _ => None,
            }
        }

        /// Returns `true` if the incoming [`Message`] contains the
        /// `group_chat_created` Service message.
        ///
        /// [More on this](https://core.telegram.org/bots/api#message)
        #[must_use]
        pub fn is_group_chat_created(&self) -> bool {
            matches!(&self.kind, GroupChatCreated(..))
        }

        #[must_use]
        pub fn group_chat_created(&self) -> Option<&MessageGroupChatCreated> {
            match &self.kind {
                GroupChatCreated(message_group_chat_created) => Some(message_group_chat_created),
                _ => None,
            }
        }

        /// Returns `true` if the incoming [`Message`] contains the
        /// `supergroup_chat_created` Service message.
        ///
        /// [More on this](https://core.telegram.org/bots/api#message)
        #[must_use]
        pub fn is_super_group_chat_created(&self) -> bool {
            matches!(&self.kind, SupergroupChatCreated(..))
        }

        #[must_use]
        pub fn super_group_chat_created(&self) -> Option<&MessageSupergroupChatCreated> {
            match &self.kind {
                SupergroupChatCreated(message_supergroup_chat_created) => {
                    Some(message_supergroup_chat_created)
                }
                _ => None,
            }
        }

        /// Returns `true` if the incoming [`Message`] contains the
        /// `channel_chat_created` Service message.
        ///
        /// [More on this](https://core.telegram.org/bots/api#message)
        #[must_use]
        pub fn is_channel_chat_created(&self) -> bool {
            matches!(&self.kind, ChannelChatCreated(..))
        }

        #[must_use]
        pub fn channel_chat_created(&self) -> Option<&MessageChannelChatCreated> {
            match &self.kind {
                ChannelChatCreated(message_channel_chat_created) => {
                    Some(message_channel_chat_created)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn message_auto_delete_timer_changed(
            &self,
        ) -> Option<&types::MessageAutoDeleteTimerChanged> {
            match &self.kind {
                MessageAutoDeleteTimerChanged(MessageMessageAutoDeleteTimerChanged {
                    message_auto_delete_timer_changed,
                }) => Some(message_auto_delete_timer_changed),
                _ => None,
            }
        }

        #[must_use]
        pub fn chat_migration(&self) -> Option<&ChatMigration> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::Migration(chat_migration), ..
                }) => Some(chat_migration),
                _ => None,
            }
        }

        // FIXME: remove references to small values (requires changing
        // `define_message_ext`)
        #[must_use]
        pub fn migrate_to_chat_id(&self) -> Option<&ChatId> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::Migration(ChatMigration::To { chat_id }),
                    ..
                }) => Some(chat_id),
                _ => None,
            }
        }

        // FIXME: remove references to small values (requires changing
        // `define_message_ext`)
        #[must_use]
        pub fn migrate_from_chat_id(&self) -> Option<&ChatId> {
            match &self.kind {
                Common(MessageCommon {
                    media_kind: MediaKind::Migration(ChatMigration::From { chat_id }),
                    ..
                }) => Some(chat_id),
                _ => None,
            }
        }

        #[must_use]
        pub fn pinned_message(&self) -> Option<&MaybeInaccessibleMessage> {
            match &self.kind {
                Pinned(MessagePinned { pinned }) => Some(pinned),
                _ => None,
            }
        }

        #[must_use]
        pub fn invoice(&self) -> Option<&types::Invoice> {
            match &self.kind {
                Invoice(MessageInvoice { invoice }) => Some(invoice),
                _ => None,
            }
        }

        #[must_use]
        pub fn successful_payment(&self) -> Option<&types::SuccessfulPayment> {
            match &self.kind {
                SuccessfulPayment(MessageSuccessfulPayment { successful_payment }) => {
                    Some(successful_payment)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn connected_website(&self) -> Option<&str> {
            match &self.kind {
                ConnectedWebsite(MessageConnectedWebsite { connected_website }) => {
                    Some(connected_website)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn write_access_allowed(&self) -> Option<&types::WriteAccessAllowed> {
            match &self.kind {
                WriteAccessAllowed(MessageWriteAccessAllowed { write_access_allowed }) => {
                    Some(write_access_allowed)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn passport_data(&self) -> Option<&types::PassportData> {
            match &self.kind {
                PassportData(MessagePassportData { passport_data }) => Some(passport_data),
                _ => None,
            }
        }

        #[must_use]
        pub fn shared_chat(&self) -> Option<&types::ChatShared> {
            match &self.kind {
                ChatShared(MessageChatShared { chat_shared }) => Some(chat_shared),
                _ => None,
            }
        }

        #[must_use]
        pub fn shared_users(&self) -> Option<&types::UsersShared> {
            match &self.kind {
                UsersShared(MessageUsersShared { users_shared }) => Some(users_shared),
                _ => None,
            }
        }

        #[must_use]
        pub fn dice(&self) -> Option<&types::Dice> {
            match &self.kind {
                Dice(MessageDice { dice }) => Some(dice),
                _ => None,
            }
        }

        #[must_use]
        pub fn proximity_alert_triggered(&self) -> Option<&types::ProximityAlertTriggered> {
            match &self.kind {
                ProximityAlertTriggered(MessageProximityAlertTriggered {
                    proximity_alert_triggered,
                }) => Some(proximity_alert_triggered),
                _ => None,
            }
        }

        #[must_use]
        pub fn boost_added(&self) -> Option<&types::ChatBoostAdded> {
            match &self.kind {
                ChatBoostAdded(MessageChatBoostAdded { boost_added }) => Some(boost_added),
                _ => None,
            }
        }

        #[must_use]
        pub fn chat_background_set(&self) -> Option<&types::ChatBackground> {
            match &self.kind {
                ChatBackground(MessageChatBackground { chat_background_set }) => {
                    Some(chat_background_set)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn checklist_tasks_done(&self) -> Option<&types::ChecklistTasksDone> {
            match &self.kind {
                ChecklistTasksDone(MessageChecklistTasksDone { checklist_tasks_done }) => {
                    Some(checklist_tasks_done)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn checklist_tasks_added(&self) -> Option<&types::ChecklistTasksAdded> {
            match &self.kind {
                ChecklistTasksAdded(MessageChecklistTasksAdded { checklist_tasks_added }) => {
                    Some(checklist_tasks_added)
                }
                _ => None,
            }
        }

        /// Returns the community-added service message payload, if present.
        #[must_use]
        pub fn community_chat_added(&self) -> Option<&types::CommunityChatAdded> {
            match &self.kind {
                CommunityChatAdded(MessageCommunityChatAdded { community_chat_added }) => {
                    Some(community_chat_added)
                }
                _ => None,
            }
        }

        /// Returns the community-removed service message payload, if present.
        #[must_use]
        pub fn community_chat_removed(&self) -> Option<&types::CommunityChatRemoved> {
            match &self.kind {
                CommunityChatRemoved(MessageCommunityChatRemoved { community_chat_removed }) => {
                    Some(community_chat_removed)
                }
                _ => None,
            }
        }

        /// Returns the community-joined service message payload, if present.
        #[must_use]
        pub fn widget(&self) -> Option<&types::Widget> {
            match &self.kind {
                Common(MessageCommon { media_kind: MediaKind::Widget(media), .. }) => {
                    Some(&media.widget)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn ton_wallet_transfer(&self) -> Option<&types::TonWalletTransfer> {
            match &self.kind {
                TonWalletTransfer(media) => Some(&media.ton_wallet_transfer),
                _ => None,
            }
        }

        #[must_use]
        pub fn paid_messages_waived(&self) -> Option<&types::PaidMessagesWaived> {
            match &self.kind {
                PaidMessagesWaived(media) => Some(&media.paid_messages_waived),
                _ => None,
            }
        }

        #[must_use]
        pub fn community_chat_joined(&self) -> Option<&types::CommunityChatJoined> {
            match &self.kind {
                CommunityChatJoined(MessageCommunityChatJoined { community_chat_joined }) => {
                    Some(community_chat_joined)
                }
                _ => None,
            }
        }

        pub fn direct_message_price_changed(&self) -> Option<&types::DirectMessagePriceChanged> {
            match &self.kind {
                DirectMessagePriceChanged(MessageDirectMessagePriceChanged {
                    direct_message_price_changed,
                }) => Some(direct_message_price_changed),
                _ => None,
            }
        }

        #[must_use]
        pub fn forum_topic_created(&self) -> Option<&types::ForumTopicCreated> {
            match &self.kind {
                ForumTopicCreated(MessageForumTopicCreated { forum_topic_created }) => {
                    Some(forum_topic_created)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn forum_topic_edited(&self) -> Option<&types::ForumTopicEdited> {
            match &self.kind {
                ForumTopicEdited(MessageForumTopicEdited { forum_topic_edited }) => {
                    Some(forum_topic_edited)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn forum_topic_closed(&self) -> Option<&types::ForumTopicClosed> {
            match &self.kind {
                ForumTopicClosed(MessageForumTopicClosed { forum_topic_closed }) => {
                    Some(forum_topic_closed)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn forum_topic_reopened(&self) -> Option<&types::ForumTopicReopened> {
            match &self.kind {
                ForumTopicReopened(MessageForumTopicReopened { forum_topic_reopened }) => {
                    Some(forum_topic_reopened)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn general_forum_topic_hidden(&self) -> Option<&types::GeneralForumTopicHidden> {
            match &self.kind {
                GeneralForumTopicHidden(MessageGeneralForumTopicHidden {
                    general_forum_topic_hidden,
                }) => Some(general_forum_topic_hidden),
                _ => None,
            }
        }

        #[must_use]
        pub fn general_forum_topic_unhidden(&self) -> Option<&types::GeneralForumTopicUnhidden> {
            match &self.kind {
                GeneralForumTopicUnhidden(MessageGeneralForumTopicUnhidden {
                    general_forum_topic_unhidden,
                }) => Some(general_forum_topic_unhidden),
                _ => None,
            }
        }

        #[must_use]
        pub fn giveaway(&self) -> Option<&types::Giveaway> {
            match &self.kind {
                Giveaway(MessageGiveaway { giveaway }) => Some(giveaway),
                _ => None,
            }
        }

        #[must_use]
        pub fn giveaway_completed(&self) -> Option<&types::GiveawayCompleted> {
            match &self.kind {
                GiveawayCompleted(MessageGiveawayCompleted { giveaway_completed }) => {
                    Some(giveaway_completed)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn giveaway_created(&self) -> Option<&types::GiveawayCreated> {
            match &self.kind {
                GiveawayCreated(MessageGiveawayCreated { giveaway_created }) => {
                    Some(giveaway_created)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn giveaway_winners(&self) -> Option<&types::GiveawayWinners> {
            match &self.kind {
                GiveawayWinners(MessageGiveawayWinners { giveaway_winners }) => {
                    Some(giveaway_winners)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn paid_message_price_changed(&self) -> Option<&types::PaidMessagePriceChanged> {
            match &self.kind {
                PaidMessagePriceChanged(MessagePaidMessagePriceChanged {
                    paid_message_price_changed,
                }) => Some(paid_message_price_changed),
                _ => None,
            }
        }

        #[must_use]
        pub fn suggested_post_approval_failed(
            &self,
        ) -> Option<&types::SuggestedPostApprovalFailed> {
            match &self.kind {
                SuggestedPostApprovalFailed(MessageSuggestedPostApprovalFailed {
                    suggested_post_approval_failed,
                }) => Some(suggested_post_approval_failed),
                _ => None,
            }
        }

        #[must_use]
        pub fn suggested_post_approved(&self) -> Option<&types::SuggestedPostApproved> {
            match &self.kind {
                SuggestedPostApproved(MessageSuggestedPostApproved { suggested_post_approved }) => {
                    Some(suggested_post_approved)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn suggested_post_declined(&self) -> Option<&types::SuggestedPostDeclined> {
            match &self.kind {
                SuggestedPostDeclined(MessageSuggestedPostDeclined { suggested_post_declined }) => {
                    Some(suggested_post_declined)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn suggested_post_paid(&self) -> Option<&types::SuggestedPostPaid> {
            match &self.kind {
                SuggestedPostPaid(MessageSuggestedPostPaid { suggested_post_paid }) => {
                    Some(suggested_post_paid)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn suggested_post_refunded(&self) -> Option<&types::SuggestedPostRefunded> {
            match &self.kind {
                SuggestedPostRefunded(MessageSuggestedPostRefunded { suggested_post_refunded }) => {
                    Some(suggested_post_refunded)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn gift_info(&self) -> Option<&types::GiftInfo> {
            match &self.kind {
                GiftInfo(MessageGiftInfo { gift }) => Some(gift),
                _ => None,
            }
        }

        #[must_use]
        pub fn gift_upgrade_sent(&self) -> Option<&types::GiftInfo> {
            match &self.kind {
                GiftUpgradeSent(message_gift_upgrade_sent) => {
                    Some(&message_gift_upgrade_sent.gift_upgrade_sent)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn unique_gift_info(&self) -> Option<&types::UniqueGiftInfo> {
            match &self.kind {
                UniqueGiftInfo(MessageUniqueGiftInfo { unique_gift }) => Some(unique_gift),
                _ => None,
            }
        }

        #[must_use]
        pub fn video_chat_scheduled(&self) -> Option<&types::VideoChatScheduled> {
            match &self.kind {
                VideoChatScheduled(MessageVideoChatScheduled { video_chat_scheduled }) => {
                    Some(video_chat_scheduled)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn video_chat_started(&self) -> Option<&types::VideoChatStarted> {
            match &self.kind {
                VideoChatStarted(MessageVideoChatStarted { video_chat_started }) => {
                    Some(video_chat_started)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn video_chat_ended(&self) -> Option<&types::VideoChatEnded> {
            match &self.kind {
                VideoChatEnded(MessageVideoChatEnded { video_chat_ended }) => {
                    Some(video_chat_ended)
                }
                _ => None,
            }
        }

        #[must_use]
        pub fn video_chat_participants_invited(
            &self,
        ) -> Option<&types::VideoChatParticipantsInvited> {
            match &self.kind {
                VideoChatParticipantsInvited(MessageVideoChatParticipantsInvited {
                    video_chat_participants_invited,
                }) => Some(video_chat_participants_invited),
                _ => None,
            }
        }

        #[must_use]
        pub fn web_app_data(&self) -> Option<&types::WebAppData> {
            match &self.kind {
                WebAppData(MessageWebAppData { web_app_data }) => Some(web_app_data),
                _ => None,
            }
        }

        #[must_use]
        pub fn reply_markup(&self) -> Option<&types::InlineKeyboardMarkup> {
            match &self.kind {
                Common(MessageCommon { reply_markup, .. }) => reply_markup.as_ref(),
                Unknown(content) => content.metadata.reply_markup.as_ref(),
                _ => None,
            }
        }

        #[must_use]
        pub fn business_connection_id(&self) -> Option<&BusinessConnectionId> {
            match &self.kind {
                Common(MessageCommon { business_connection_id, .. }) => {
                    business_connection_id.as_ref()
                }
                Unknown(content) => content.metadata.business_connection_id.as_ref(),
                _ => None,
            }
        }

        #[must_use]
        pub fn external_reply(&self) -> Option<&ExternalReplyInfo> {
            match &self.kind {
                Common(MessageCommon { external_reply, .. }) => external_reply.as_ref(),
                Unknown(content) => content.metadata.external_reply.as_ref(),
                _ => None,
            }
        }

        #[must_use]
        pub fn is_automatic_forward(&self) -> bool {
            match &self.kind {
                Common(MessageCommon { is_automatic_forward, .. }) => *is_automatic_forward,
                Unknown(content) => content.metadata.is_automatic_forward,
                _ => false,
            }
        }

        #[must_use]
        pub fn has_protected_content(&self) -> bool {
            match &self.kind {
                Common(MessageCommon { has_protected_content, .. }) => *has_protected_content,
                Unknown(content) => content.metadata.has_protected_content,
                _ => false,
            }
        }

        #[must_use]
        pub fn is_from_offline(&self) -> bool {
            match &self.kind {
                Common(MessageCommon { is_from_offline, .. }) => *is_from_offline,
                Unknown(content) => content.metadata.is_from_offline,
                _ => false,
            }
        }

        /// Common message (text, image, etc).
        fn common(&self) -> Option<&MessageCommon> {
            match &self.kind {
                Common(message) => Some(message),
                _ => None,
            }
        }

        // FIXME: add more getters for other types of messages
    }
}

#[path = "message_link_policy.rs"]
mod message_link_policy;

impl Message {
    fn ordinary_link_id(&self) -> Option<MessageId> {
        message_link_policy::ordinary_link_markers(
            self.ephemeral_message_id.is_some(),
            self.receiver_user.is_some(),
        )
        .then_some(self.id)
    }

    /// Produces a direct link to this message.
    ///
    /// Note that for private groups the link will only be accessible for group
    /// members.
    ///
    /// Returns `None` for private chats (i.e.: DMs) and private groups (not
    /// supergroups).
    /// Also returns `None` if this message is ephemeral or its ID is not
    /// positive.
    #[must_use]
    pub fn url(&self) -> Option<Url> {
        Self::url_of(self.chat.id, self.chat.username(), self.ordinary_link_id()?)
    }

    /// Produces a direct link to a message in a chat.
    ///
    /// If you have a `Message` object, use [`url`] instead.
    /// This function should only be used if you have limited information about
    /// the message (chat id, username of the chat, if any and its id).
    ///
    /// Note that for private groups the link will only be accessible for group
    /// members.
    ///
    /// Returns `None` for private chats (i.e.: DMs) and private groups (not
    /// supergroups).
    /// Also returns `None` if `message_id` is not positive.
    ///
    /// [`url`]: Message::url
    #[track_caller]
    #[must_use]
    pub fn url_of(
        chat_id: ChatId,
        chat_username: Option<&str>,
        message_id: MessageId,
    ) -> Option<Url> {
        use BareChatId::*;

        if !message_link_policy::positive_link_id(message_id.0) {
            return None;
        }

        // Note: `t.me` links use bare chat ids
        let chat_id = match chat_id.to_bare() {
            // For private chats (i.e.: DMs) we can't produce "normal" t.me
            // link.
            //
            // There are "tg://openmessage?user_id={0}&message_id={1}" links,
            // which are supposed to open any chat, including private messages,
            // but they are only supported by some telegram clients (e.g. Plus
            // Messenger, Telegram for Android 4.9+).
            User(_) => return None,
            // Similarly to user chats, there is no way to create a link to a
            // message in a normal, private group.
            //
            // (public groups are always supergroup which are in turn channels).
            Group(_) => return None,
            Channel(id) => id,
        };

        // Delegates to the teloxide-url leaf (#215), which owns the
        // t.me path grammar and validates the username; invalid wire
        // usernames now yield `None` instead of a fabricated link.
        match chat_username {
            // If it's public group (i.e. not DM, not private group), we can
            // produce "normal" t.me link (accessible to everyone).
            Some(username) => {
                teloxide_url::message_url_username(username, message_id.0, None, None, None)
            }
            // For private supergroups and channels we produce "private" t.me/c
            // links. These are only accessible to the group members.
            None => i64::try_from(chat_id).ok().and_then(|bare| {
                teloxide_url::private_message_url(bare, message_id.0, None, None, None)
            }),
        }
    }

    /// Produces a direct link to a comment on this post.
    ///
    /// Note that for private channels the link will only be accessible for
    /// channel members.
    ///
    /// Returns `None` for private chats (i.e.: DMs) and private groups (not
    /// supergroups).
    /// Also returns `None` if this message is ephemeral or either ID is not
    /// positive.
    #[must_use]
    pub fn comment_url(&self, comment_id: MessageId) -> Option<Url> {
        Self::comment_url_of(
            self.chat.id,
            self.chat.username(),
            self.ordinary_link_id()?,
            comment_id,
        )
    }

    /// Produces a direct link to a comment on a post.
    ///
    /// If you have a `Message` object of the channel post, use [`comment_url`]
    /// instead. This function should only be used if you have limited
    /// information about the message (channel id, username of the channel,
    /// if any, post id and comment id).
    ///
    /// Note that for private channels the link will only be accessible for
    /// channel members.
    ///
    /// Returns `None` for private chats (i.e.: DMs) and private groups (not
    /// supergroups).
    /// Also returns `None` if either ID is not positive.
    ///
    /// [`comment_url`]: Message::comment_url
    #[must_use]
    pub fn comment_url_of(
        channel_id: ChatId,
        channel_username: Option<&str>,
        post_id: MessageId,
        comment_id: MessageId,
    ) -> Option<Url> {
        if !message_link_policy::positive_link_id(comment_id.0) {
            return None;
        }
        Self::url_of(channel_id, channel_username, post_id).map(|mut url| {
            url.query_pairs_mut().clear().append_pair("comment", &comment_id.0.to_string());
            url
        })
    }

    /// Produces a direct link to this message in a given thread.
    ///
    /// "Thread" is a group of messages that reply to each other in a tree-like
    /// structure. `thread_starter_msg_id` is the id of the first message in
    /// the thread, the root of the tree.
    ///
    /// Note that for private groups the link will only be accessible for group
    /// members.
    ///
    /// Returns `None` for private chats (i.e.: DMs) and private groups (not
    /// supergroups).
    /// Also returns `None` if this message is ephemeral or either ID is not
    /// positive.
    #[must_use]
    pub fn url_in_thread(&self, thread_starter_msg_id: MessageId) -> Option<Url> {
        Self::url_in_thread_of(
            self.chat.id,
            self.chat.username(),
            thread_starter_msg_id,
            self.ordinary_link_id()?,
        )
    }

    /// Produces a direct link to a message in a given thread.
    ///
    /// If you have a `Message` object of the channel post, use
    /// [`url_in_thread`] instead. This function should only be used if you
    /// have limited information about the message (chat id, username of the
    /// chat, if any, thread starter id and message id).
    ///
    /// "Thread" is a group of messages that reply to each other in a tree-like
    /// structure. `thread_starter_msg_id` is the id of the first message in
    /// the thread, the root of the tree.
    ///
    /// Note that for private groups the link will only be accessible for group
    /// members.
    ///
    /// Returns `None` for private chats (i.e.: DMs) and private groups (not
    /// supergroups).
    /// Also returns `None` if either ID is not positive.
    ///
    /// [`url_in_thread`]: Message::url_in_thread
    #[must_use]
    pub fn url_in_thread_of(
        chat_id: ChatId,
        chat_username: Option<&str>,
        thread_starter_msg_id: MessageId,
        message_id: MessageId,
    ) -> Option<Url> {
        if !message_link_policy::positive_link_id(thread_starter_msg_id.0) {
            return None;
        }
        Self::url_of(chat_id, chat_username, message_id).map(|mut url| {
            url.query_pairs_mut()
                .clear()
                .append_pair("thread", &thread_starter_msg_id.0.to_string());
            url
        })
    }

    /// Returns message entities that represent text formatting.
    ///
    /// This function returns `Some(entities)` for **text messages** and
    /// `None` for all other kinds of messages (including photos with
    /// captions).
    ///
    /// See also: [`parse_caption_entities`].
    ///
    /// [`parse_caption_entities`]: Message::parse_caption_entities
    #[must_use]
    pub fn parse_entities(&self) -> Option<Vec<MessageEntityRef<'_>>> {
        self.text().zip(self.entities()).map(|(t, e)| MessageEntityRef::parse(t, e))
    }

    /// Returns message entities that represent text formatting.
    ///
    /// This function returns `Some(entities)` for **media messages** and
    /// `None` for all other kinds of messages (including text messages).
    ///
    /// See also: [`parse_entities`].
    ///
    /// [`parse_entities`]: Message::parse_entities
    #[must_use]
    pub fn parse_caption_entities(&self) -> Option<Vec<MessageEntityRef<'_>>> {
        self.caption().zip(self.caption_entities()).map(|(t, e)| MessageEntityRef::parse(t, e))
    }

    /// Returns all users that are "contained" in this `Message` structure.
    ///
    /// This might be useful to track information about users.
    ///
    /// Note that this function may return quite a few users as it scans
    /// replies, message entities and more. Also note that this
    /// function can return duplicate users.
    ///
    /// Direct user fields are yielded after `from`/`via_bot` in the order
    /// `sender_business_bot`, `receiver_user`,
    /// `direct_messages_topic.user`. Nested service payloads (e.g.
    /// checklist completion users) are intentionally not traversed.
    ///
    /// In earlier versions of the `teloixde-core`, this function
    /// returned mentioned users in [`chat`] from which the Message was
    /// forwarded. E.g. from pinned messages in the chat. This functionality
    /// was lost with the TBA 7.3 update.
    ///
    /// [`chat`]: Self::forward_from_chat
    pub fn mentioned_users(&self) -> impl Iterator<Item = &User> {
        MentionedMessageUsers {
            next_message: Some(self),
            prefix: None,
            suffix: None,
            after_reply: Vec::new(),
            prefix_for: Self::direct_mentioned_users,
            suffix_for: MessageUserSources::remaining_users,
        }
    }

    fn direct_mentioned_users(&self) -> impl Iterator<Item = &User> {
        self.from
            .iter()
            .chain(self.via_bot.as_ref())
            .chain(self.sender_business_bot.as_ref())
            .chain(self.receiver_user.as_ref())
            .chain(self.direct_messages_topic.as_ref().and_then(|topic| topic.user.as_ref()))
    }
}

// Direct users precede the reply; other sources follow it. Keep the
// delayed suffixes instead of recursively calling a boxed iterator.
struct MentionedMessageUsers<'a, P, S, Prefix, Suffix> {
    next_message: Option<&'a Message>,
    prefix: Option<P>,
    suffix: Option<S>,
    after_reply: Vec<MessageUserSources<'a>>,
    prefix_for: Prefix,
    suffix_for: Suffix,
}

impl<'a, P, S, Prefix, Suffix> Iterator for MentionedMessageUsers<'a, P, S, Prefix, Suffix>
where
    P: Iterator<Item = &'a User>,
    S: Iterator<Item = &'a User>,
    Prefix: Fn(&'a Message) -> P,
    Suffix: Fn(MessageUserSources<'a>) -> S,
{
    type Item = &'a User;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(user) = self.prefix.as_mut().and_then(Iterator::next) {
                return Some(user);
            }
            if let Some(message) = self.next_message.take() {
                let sources = MessageUserSources::from_kind(&message.kind);
                self.prefix = Some((self.prefix_for)(message));
                if let Some(reply) = sources.reply {
                    self.after_reply.push(sources);
                    self.next_message = Some(reply);
                } else {
                    self.suffix = Some((self.suffix_for)(sources));
                }
                continue;
            }
            if let Some(user) = self.suffix.as_mut().and_then(Iterator::next) {
                return Some(user);
            }
            self.suffix = Some((self.suffix_for)(self.after_reply.pop()?));
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let mut lower = 0_usize;
        let mut upper = Some(0_usize);
        let mut add = |(min, max): (usize, Option<usize>)| {
            lower = lower.saturating_add(min);
            upper = upper.zip(max).and_then(|(left, right)| left.checked_add(right));
        };
        if let Some(prefix) = &self.prefix {
            add(prefix.size_hint());
        }
        if let Some(suffix) = &self.suffix {
            add(suffix.size_hint());
        }
        for &sources in &self.after_reply {
            add((self.suffix_for)(sources).size_hint());
        }
        let mut next = self.next_message;
        while let Some(message) = next {
            let sources = MessageUserSources::from_kind(&message.kind);
            next = sources.reply;
            add((self.prefix_for)(message).size_hint());
            add((self.suffix_for)(sources).size_hint());
        }
        (lower, upper)
    }
}

// Only one MessageKind can contribute these mutually exclusive sources.
#[derive(Clone, Copy, Default)]
struct MessageUserSources<'a> {
    reply: Option<&'a Message>,
    forward_origin: Option<&'a MessageOrigin>,
    media: Option<&'a MediaKind>,
    other_users: &'a [User],
    proximity: Option<[&'a User; 2]>,
}

impl<'a> MessageUserSources<'a> {
    fn remaining_users(self) -> impl Iterator<Item = &'a User> {
        use crate::util::flatten;

        let forwarded_user = match self.forward_origin {
            Some(MessageOrigin::User { sender_user, .. }) => Some(sender_user),
            Some(
                MessageOrigin::HiddenUser { .. }
                | MessageOrigin::Chat { .. }
                | MessageOrigin::Channel { .. },
            )
            | None => None,
        };
        forwarded_user
            .into_iter()
            .chain(self.other_users)
            .chain(flatten(self.proximity))
            .chain(flatten(self.media.map(MediaKind::mentioned_users)))
    }

    fn from_kind(kind: &'a MessageKind) -> Self {
        match kind {
            MessageKind::Common(common) => Self {
                reply: common.reply_to_message.as_deref(),
                forward_origin: common.forward_origin.as_ref(),
                media: Some(&common.media_kind),
                ..Self::default()
            },
            MessageKind::Unknown(content) => Self {
                reply: content.metadata.reply_to_message.as_deref(),
                forward_origin: content.metadata.forward_origin.as_ref(),
                ..Self::default()
            },
            MessageKind::NewChatMembers(message) => {
                Self { other_users: &message.new_chat_members, ..Self::default() }
            }
            MessageKind::LeftChatMember(message) => Self {
                other_users: std::slice::from_ref(&message.left_chat_member),
                ..Self::default()
            },
            MessageKind::WriteAccessAllowed(message) => Self {
                other_users: message.write_access_allowed.inviter.as_slice(),
                ..Self::default()
            },
            MessageKind::ProximityAlertTriggered(message) => {
                let alert = &message.proximity_alert_triggered;
                Self { proximity: Some([&alert.traveler, &alert.watcher]), ..Self::default() }
            }
            MessageKind::VideoChatParticipantsInvited(message) => Self {
                other_users: &message.video_chat_participants_invited.users,
                ..Self::default()
            },
            // Existing traversal does not inspect these nested service
            // payloads.
            MessageKind::Pinned(_)
            | MessageKind::GiveawayCompleted(_)
            | MessageKind::GiveawayWinners(_)
            | MessageKind::ChecklistTasksDone(_)
            | MessageKind::ChecklistTasksAdded(_)
            | MessageKind::SuggestedPostApproved(_)
            | MessageKind::SuggestedPostApprovalFailed(_)
            | MessageKind::SuggestedPostDeclined(_)
            | MessageKind::SuggestedPostPaid(_)
            | MessageKind::SuggestedPostRefunded(_)
            | MessageKind::ChatOwnerLeft(_)
            | MessageKind::ChatOwnerChanged(_)
            | MessageKind::ManagedBotCreated(_)
            | MessageKind::GiftInfo(_)
            | MessageKind::GiftUpgradeSent(_)
            | MessageKind::UniqueGiftInfo(_)
            | MessageKind::PollOptionAdded(_)
            | MessageKind::PollOptionDeleted(_) => Self::default(),
            // Chat, topic and community metadata.
            MessageKind::NewChatTitle(_)
            | MessageKind::NewChatPhoto(_)
            | MessageKind::DeleteChatPhoto(_)
            | MessageKind::GroupChatCreated(_)
            | MessageKind::SupergroupChatCreated(_)
            | MessageKind::ChannelChatCreated(_)
            | MessageKind::MessageAutoDeleteTimerChanged(_)
            | MessageKind::ChatBoostAdded(_)
            | MessageKind::ChatBackground(_)
            | MessageKind::CommunityChatAdded(_)
            | MessageKind::CommunityChatJoined(_)
            | MessageKind::CommunityChatRemoved(_)
            | MessageKind::ForumTopicCreated(_)
            | MessageKind::ForumTopicEdited(_)
            | MessageKind::ForumTopicClosed(_)
            | MessageKind::ForumTopicReopened(_)
            | MessageKind::GeneralForumTopicHidden(_)
            | MessageKind::GeneralForumTopicUnhidden(_) => Self::default(),
            // Payment, giveaway and other service data.
            MessageKind::Giveaway(_)
            | MessageKind::GiveawayCreated(_)
            | MessageKind::Invoice(_)
            | MessageKind::SuccessfulPayment(_)
            | MessageKind::RefundedPayment(_)
            | MessageKind::TonWalletTransfer(_)
            | MessageKind::PaidMessagesWaived(_)
            | MessageKind::DirectMessagePriceChanged(_)
            | MessageKind::PaidMessagePriceChanged(_) => Self::default(),
            // Other service events; explicit for closed-enum coverage.
            MessageKind::ChatShared(_)
            | MessageKind::UsersShared(_)
            | MessageKind::ConnectedWebsite(_)
            | MessageKind::PassportData(_)
            | MessageKind::Dice(_)
            | MessageKind::VideoChatScheduled(_)
            | MessageKind::VideoChatStarted(_)
            | MessageKind::VideoChatEnded(_)
            | MessageKind::WebAppData(_) => Self::default(),
            MessageKind::Empty {} => Self::default(),
        }
    }
}

impl MediaKind {
    fn mentioned_users(&self) -> impl Iterator<Item = &User> {
        use crate::util::{flatten, mentioned_users_from_entities};

        let (game, entities, poll): (_, Option<&[MessageEntity]>, _) = match self {
            Self::Game(media) => (Some(&media.game), None, None),
            Self::Poll(media) => (None, None, Some(&media.poll)),
            Self::Text(MediaText { entities, .. }) => (None, Some(entities), None),
            Self::Animation(MediaAnimation { caption_entities, .. })
            | Self::Audio(MediaAudio { caption_entities, .. })
            | Self::Document(MediaDocument { caption_entities, .. })
            | Self::PaidMedia(MediaPaid { caption_entities, .. })
            | Self::Photo(MediaPhoto { caption_entities, .. })
            | Self::LivePhoto(MediaLivePhoto { caption_entities, .. })
            | Self::Video(MediaVideo { caption_entities, .. })
            | Self::Widget(MediaWidget { caption_entities, .. })
            | Self::Voice(MediaVoice { caption_entities, .. }) => {
                (None, Some(caption_entities), None)
            }
            Self::Contact(_)
            | Self::Venue(_)
            | Self::Location(_)
            | Self::RichMessage(_)
            | Self::Checklist(_)
            | Self::Sticker(_)
            | Self::Story(_)
            | Self::VideoNote(_)
            | Self::Migration(_) => (None, None, None),
        };
        let content = flatten(game.map(Game::mentioned_users))
            .chain(flatten(entities.map(mentioned_users_from_entities)));
        content.chain(flatten(poll.map(Poll::mentioned_users)))
    }
}

/// Implemented for syntax sugar, see issue <https://github.com/teloxide/teloxide/issues/1143>
impl From<Message> for MessageId {
    fn from(message: Message) -> MessageId {
        message.id
    }
}

impl From<&Message> for MessageId {
    fn from(message: &Message) -> MessageId {
        message.id
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use chrono::DateTime;
    use cool_asserts::assert_matches;
    use serde_json::{from_str, Value};

    use super::is_known_message_field;
    use crate::types::*;

    // Differential oracle: the getter-based traversal before the refactor.
    fn legacy_mentioned_users(message: &Message) -> impl Iterator<Item = &User> {
        use crate::util::{flatten, mentioned_users_from_entities};

        let sender_and_reply = message.from.iter().chain(message.via_bot.as_ref()).chain(flatten(
            message.reply_to_message().map(|reply| -> Box<dyn Iterator<Item = &User> + '_> {
                Box::new(legacy_mentioned_users(reply))
            }),
        ));

        let related_users = flatten(message.new_chat_members())
            .chain(message.left_chat_member())
            .chain(message.forward_from_user())
            .chain(message.write_access_allowed().and_then(|access| access.inviter.as_ref()));

        let mentioned_in_content = flatten(message.game().map(Game::mentioned_users))
            .chain(flatten(message.entities().map(mentioned_users_from_entities)))
            .chain(flatten(message.caption_entities().map(mentioned_users_from_entities)));

        let event_users = flatten(message.poll().map(Poll::mentioned_users))
            .chain(flatten(message.proximity_alert_triggered().map(|a| [&a.traveler, &a.watcher])))
            .chain(flatten(message.video_chat_participants_invited().map(|i| &i.users)));

        sender_and_reply.chain(related_users).chain(mentioned_in_content).chain(event_users)
    }

    #[test]
    fn mentioned_users_yields_nested_suffixes_in_reply_order() {
        let user = |id| serde_json::json!({ "id": id, "is_bot": false, "first_name": "User" });
        let chat = serde_json::json!({ "id": 10, "type": "private", "first_name": "User" });
        let mention = |id| {
            serde_json::json!({
                "type": "text_mention", "offset": 0, "length": 1, "user": user(id)
            })
        };
        let message = |id, reply: Option<Value>| {
            let mut value = serde_json::json!({
                "message_id": id, "date": 123, "chat": chat, "from": user(id), "text": "x",
                "entities": [mention(id + 10)]
            });
            if let Some(reply) = reply {
                value["reply_to_message"] = reply;
            }
            value
        };
        let outer: Message =
            serde_json::from_value(message(1, Some(message(2, Some(message(3, None)))))).unwrap();
        let mut users = outer.mentioned_users().map(|user| user.id.0);
        // Partial consumption must not skip the inner suffix or revisit ancestors.
        assert_eq!(users.next(), Some(1));
        assert_eq!(users.by_ref().collect::<Vec<_>>(), [2, 3, 13, 12, 11]);
        assert_eq!(users.next(), None);
        fn requires_send_sync(_: impl Send + Sync) {}
        requires_send_sync(outer.mentioned_users());
    }

    #[test]
    fn mentioned_users_preserves_source_order_and_duplicates() {
        let user = |id| serde_json::json!({ "id": id, "is_bot": false, "first_name": "User" });
        let chat = serde_json::json!({ "id": 10, "type": "private", "first_name": "User" });
        let message: Message = serde_json::from_value(serde_json::json!({
            "message_id": 1,
            "date": 123,
            "chat": chat,
            "from": user(1),
            "via_bot": { "id": 2, "is_bot": true, "first_name": "Bot" },
            "reply_to_message": {
                "message_id": 2, "date": 123, "chat": chat, "from": user(3), "text": "reply"
            },
            "text": "one",
            "entities": [{ "type": "text_mention", "offset": 0, "length": 3, "user": user(1) }]
        }))
        .unwrap();

        let ids: Vec<_> = message.mentioned_users().map(|user| user.id).collect();
        assert_eq!(ids, [UserId(1), UserId(2), UserId(3), UserId(1)]);
        assert!(message.mentioned_users().eq(legacy_mentioned_users(&message)));
    }

    #[test]
    fn mentioned_users_includes_direct_sender_fields() {
        let user = |id| serde_json::json!({ "id": id, "is_bot": false, "first_name": "User" });
        let message_json = serde_json::json!({
            "message_id": 1,
            "date": 123,
            "chat": { "id": 10, "type": "private", "first_name": "User" },
            "from": user(1),
            "via_bot": user(2),
            "sender_business_bot": user(3),
            "receiver_user": user(4),
            "direct_messages_topic": { "topic_id": 7, "user": user(5) },
            "reply_to_message": {
                "message_id": 2,
                "date": 122,
                "chat": { "id": 10, "type": "private", "first_name": "User" },
                "from": user(3),
                "sender_business_bot": user(6),
                "text": "reply"
            },
            "forward_origin": { "type": "user", "date": 121, "sender_user": user(7) },
            "text": "hi"
        });
        let expected = [1, 2, 3, 4, 5, 3, 6, 7].map(UserId);
        let message: Message = serde_json::from_value(message_json.clone()).unwrap();
        let ids: Vec<_> = message.mentioned_users().map(|user| user.id).collect();
        assert_eq!(ids, expected);

        let update: crate::types::Update = serde_json::from_value(serde_json::json!({
            "update_id": 9,
            "message": message_json
        }))
        .unwrap();
        let ids: Vec<_> = update.mentioned_users().map(|user| user.id).collect();
        assert_eq!(ids, expected);
    }

    #[test]
    fn mentioned_users_matches_getters_for_distinct_message_kinds() {
        use serde_json::json;
        let user = |id| json!({"id": id, "is_bot": false, "first_name": "User"});
        let chat = json!({"id": 10, "type": "private", "first_name": "User"});
        let entity =
            |id| json!({"type": "text_mention", "offset": 0, "length": 1, "user": user(id)});
        let cases = [
            (json!({"new_chat_members": [user(2), user(1)]}), vec![1, 2, 1]),
            (json!({"left_chat_member": user(2)}), vec![1, 2]),
            (
                json!({"proximity_alert_triggered": {
                    "traveler": user(2), "watcher": user(3), "distance": 1
                }}),
                vec![1, 2, 3],
            ),
            (
                json!({"video_chat_participants_invited": {"users": [user(2), user(1)]}}),
                vec![1, 2, 1],
            ),
            (json!({"write_access_allowed": {"inviter": user(2)}}), vec![1, 2]),
            (
                json!({"photo": [{"file_id": "id", "file_unique_id": "uid", "width": 1, "height": 1}],
                    "caption": "x", "caption_entities": [entity(2)]}),
                vec![1, 2],
            ),
            (
                json!({"text": "x", "entities": [entity(3)], "forward_origin": {
                    "type": "user", "date": 123, "sender_user": user(2)
                }}),
                vec![1, 2, 3],
            ),
            (
                json!({"pinned_message": {"message_id": 2, "date": 123, "chat": chat,
                "from": user(2), "text": "pin"}}),
                vec![1],
            ),
        ];
        for (fields, wanted) in cases {
            let mut input = json!({"message_id": 1, "date": 123, "chat": chat, "from": user(1)});
            input.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
            let message: Message = serde_json::from_value(input).unwrap();
            let current = message.mentioned_users();
            let legacy = legacy_mentioned_users(&message);
            assert_eq!(current.size_hint(), legacy.size_hint());
            assert!(current.eq(legacy));
            assert_eq!(message.mentioned_users().map(|u| u.id.0).collect::<Vec<_>>(), wanted);
        }
    }

    #[test]
    fn into_reply_to_message_matches_borrowed_getter() {
        // Direct equivalence (independent of the dispatcher): the consuming
        // projection must return exactly `reply_to_message().cloned()` for
        // every MessageKind branch it handles, including the
        // Unknown-metadata branch and kinds with no reply field at all.
        use serde_json::json;
        let chat = json!({ "id": 1, "type": "private", "first_name": "Tester" });
        let text_msg = |id: i32, reply: Option<Value>| {
            let mut msg = json!({
                "message_id": id, "date": 1569518829, "chat": chat, "text": "x"
            });
            if let Some(reply) = reply {
                msg["reply_to_message"] = reply;
            }
            msg
        };
        let decode = |value: Value| -> Message { serde_json::from_value(value).unwrap() };

        // Common with a reply.
        let common = decode(text_msg(100, Some(text_msg(50, None))));
        assert!(matches!(common.kind, MessageKind::Common(_)));
        let expected = common.reply_to_message().cloned();
        assert_eq!(expected.as_ref().map(|m| m.id.0), Some(50));
        assert_eq!(common.into_reply_to_message(), expected);

        // Nested reply (depth >= 2): the moved reply keeps its own reply.
        let nested = decode(text_msg(100, Some(text_msg(50, Some(text_msg(10, None))))));
        let expected = nested.reply_to_message().cloned();
        assert_eq!(expected.as_ref().and_then(|m| m.reply_to_message()).map(|m| m.id.0), Some(10));
        assert_eq!(nested.into_reply_to_message(), expected);

        // Unknown-metadata carrying a reply (unrecognized content field).
        let mut unknown_json = text_msg(100, Some(text_msg(50, None)));
        unknown_json.as_object_mut().unwrap().remove("text");
        unknown_json["some_future_content"] = json!({ "x": 1 });
        let unknown = decode(unknown_json);
        assert!(matches!(unknown.kind, MessageKind::Unknown(_)), "{:?}", unknown.kind);
        let expected = unknown.reply_to_message().cloned();
        assert_eq!(expected.as_ref().map(|m| m.id.0), Some(50));
        assert_eq!(unknown.into_reply_to_message(), expected);

        // Service/pinned message without a reply: neither getter nor the
        // consuming projection yields a message (the pinned message itself
        // is metadata, not `reply_to_message`).
        let pinned = decode(json!({
            "message_id": 100, "date": 1569518829, "chat": chat,
            "pinned_message": text_msg(50, None),
        }));
        assert!(matches!(pinned.kind, MessageKind::Pinned(_)), "{:?}", pinned.kind);
        assert_eq!(pinned.reply_to_message(), None);
        assert_eq!(pinned.into_reply_to_message(), None);

        // Plain Common message without a reply.
        let plain = decode(text_msg(100, None));
        assert_eq!(plain.reply_to_message().cloned(), plain.into_reply_to_message());
    }

    fn collect_top_level_message_fields(
        schema: &Value,
        definitions: &Value,
        fields: &mut HashSet<String>,
    ) {
        if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
            let definition_name =
                reference.strip_prefix("#/$defs/").expect("Message schema uses local definitions");
            let definition = definitions
                .get(definition_name)
                .expect("referenced Message schema definition exists");
            collect_top_level_message_fields(definition, definitions, fields);
        }

        if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
            fields.extend(properties.keys().cloned());
        }

        for union in ["anyOf", "oneOf", "allOf"] {
            if let Some(variants) = schema.get(union).and_then(Value::as_array) {
                for variant in variants {
                    collect_top_level_message_fields(variant, definitions, fields);
                }
            }
        }
    }

    #[test]
    fn message_field_ownership_covers_the_complete_rust_schema() {
        let schema = serde_json::to_value(schemars::schema_for!(Message))
            .expect("Message schema serializes");
        let mut fields = HashSet::new();
        collect_top_level_message_fields(&schema, &schema["$defs"], &mut fields);

        for field in fields {
            assert!(
                is_known_message_field(&field),
                "production Message field {field:?} is missing from the ownership registry"
            );
        }
    }

    #[test]
    fn empty_unknown_message_content_cannot_be_serialized() {
        let unknown = UnknownMessageContent {
            content: serde_json::Map::new(),
            metadata: MessageCommonMetadata::default(),
        };
        let error = serde_json::to_string(&MessageKind::Unknown(unknown)).unwrap_err();

        assert_eq!(
            error.to_string(),
            "unknown message content must contain at least one opaque field"
        );
    }

    #[test]
    fn de_media_forwarded() {
        let json = r#"{
          "message_id": 198283,
          "from": {
            "id": 250918540,
            "is_bot": false,
            "first_name": "Андрей",
            "last_name": "Власов",
            "username": "aka_dude",
            "language_code": "en"
          },
          "chat": {
            "id": 250918540,
            "first_name": "Андрей",
            "last_name": "Власов",
            "username": "aka_dude",
            "type": "private"
          },
          "date": 1567927221,
          "video": {
            "duration": 13,
            "width": 512,
            "height": 640,
            "mime_type": "video/mp4",
            "thumbnail": {
              "file_id": "AAQCAAOmBAACBf2oS53pByA-I4CWWCObDwAEAQAHbQADMWcAAhYE",
              "file_unique_id":"",
              "file_size": 10339,
              "width": 256,
              "height": 320
            },
            "file_id": "BAADAgADpgQAAgX9qEud6QcgPiOAlhYE",
            "file_unique_id":"",
            "file_size": 1381334
          }
        }"#;
        let message = from_str::<Message>(json);
        assert!(message.is_ok());
    }

    #[test]
    fn de_shared_chat() {
        let json = r#"{
            "message_id": 198283,
            "chat": {
              "id": 250918540,
              "first_name": "Андрей",
              "last_name": "Власов",
              "username": "aka_dude",
              "type": "private"
            },
            "date": 1567927221,
            "chat_shared": {
                "request_id": 348349,
                "chat_id": 384939
            }
          }"#;
        let message = from_str::<Message>(json);
        assert!(message.is_ok());
        assert_eq!(
            message.unwrap(),
            Message {
                id: MessageId(198283),
                thread_id: None,
                direct_messages_topic: None,
                from: None,
                sender_chat: None,
                sender_tag: None,
                date: chrono::DateTime::from_timestamp(1567927221, 0).unwrap(),
                is_topic_message: false,
                is_paid_post: false,
                suggested_post_info: None,
                chat: Chat {
                    id: ChatId(250918540),
                    kind: ChatKind::Private(ChatPrivate {
                        first_name: Some("Андрей".to_string()),
                        last_name: Some("Власов".to_string()),
                        username: Some("aka_dude".to_string()),
                    }),
                },
                sender_business_bot: None,
                receiver_user: None,
                ephemeral_message_id: None,
                kind: MessageKind::ChatShared(MessageChatShared {
                    chat_shared: ChatShared {
                        request_id: RequestId(348349),
                        chat_id: ChatId(384939),
                        title: None,
                        username: None,
                        photo: None,
                    }
                }),
                via_bot: None
            }
        );
    }

    #[test]
    fn de_media_group_forwarded() {
        let json = r#"{
          "message_id": 198283,
          "from": {
            "id": 250918540,
            "is_bot": false,
            "first_name": "Андрей",
            "last_name": "Власов",
            "username": "aka_dude",
            "language_code": "en"
          },
          "chat": {
            "id": 250918540,
            "first_name": "Андрей",
            "last_name": "Власов",
            "username": "aka_dude",
            "type": "private"
          },
          "date": 1567927221,
          "media_group_id": "12543417770506682",
          "video": {
            "duration": 13,
            "width": 512,
            "height": 640,
            "mime_type": "video/mp4",
            "thumbnail": {
              "file_id": "AAQCAAOmBAACBf2oS53pByA-I4CWWCObDwAEAQAHbQADMWcAAhYE",
              "file_unique_id":"",
              "file_size": 10339,
              "width": 256,
              "height": 320
            },
            "file_id": "BAADAgADpgQAAgX9qEud6QcgPiOAlhYE",
            "file_unique_id":"",
            "file_size": 1381334
          }
        }"#;
        let message = from_str::<Message>(json);
        assert!(message.is_ok());
    }

    #[test]
    fn de_text() {
        let json = r#"{
          "message_id": 199785,
          "from": {
           "id": 250918540,
           "is_bot": false,
           "first_name": "Андрей",
           "last_name": "Власов",
           "username": "aka_dude",
           "language_code": "en"
          },
          "chat": {
           "id": 250918540,
           "first_name": "Андрей",
           "last_name": "Власов",
           "username": "aka_dude",
           "type": "private"
          },
          "date": 1568289890,
          "text": "Лол кек 😂"
         }"#;
        let message = from_str::<Message>(json);
        assert!(message.is_ok());
    }

    #[test]
    fn de_sticker() {
        let json = r#"{
            "message_id": 199787,
            "from": {
                "id": 250918540,
                "is_bot": false,
                "first_name": "Андрей",
                "last_name": "Власов",
                "username": "aka_dude",
                "language_code": "en"
            },
            "chat": {
                "id": 250918540,
                "first_name": "Андрей",
                "last_name": "Власов",
                "username": "aka_dude",
                "type": "private"
            },
            "date": 1568290188,
            "sticker": {
                "width": 512,
                "height": 512,
                "emoji": "😡",
                "set_name": "AdvenTimeAnim",
                "is_animated": true,
                "is_video": false,
                "type": "regular",
                "thumbnail": {
                    "file_id": "AAMCAgADGQEAARIt0GMwiZ6n4nRbxdpM3pL8vPX6PVAhAAIjAAOw0PgMaabKAcaXKCABAAdtAAMpBA",
                    "file_unique_id": "AQADIwADsND4DHI",
                    "file_size": 4118,
                    "width": 128,
                    "height": 128
                },
                "file_id": "CAACAgIAAxkBAAESLdBjMImep-J0W8XaTN6S_Lz1-j1QIQACIwADsND4DGmmygHGlyggKQQ",
                "file_unique_id": "AgADIwADsND4DA",
                "file_size": 16639
            }
        }"#;
        from_str::<Message>(json).unwrap();
    }

    #[test]
    fn de_image() {
        let json = r#"{
          "message_id": 199791,
          "from": {
           "id": 250918540,
           "is_bot": false,
           "first_name": "Андрей",
           "last_name": "Власов",
           "username": "aka_dude",
           "language_code": "en"
          },
          "chat": {
           "id": 250918540,
           "first_name": "Андрей",
           "last_name": "Власов",
           "username": "aka_dude",
           "type": "private"
          },
          "date": 1568290622,
          "photo": [
           {
            "file_id": "AgADAgAD36sxG-PX0UvQSXIn9rccdw-ACA4ABAEAAwIAA20AAybcBAABFgQ",
            "file_unique_id":"",
            "file_size": 18188,
            "width": 320,
            "height": 239
           },
           {
            "file_id": "AgADAgAD36sxG-PX0UvQSXIn9rccdw-ACA4ABAEAAwIAA3gAAyfcBAABFgQ",
            "file_unique_id":"",
            "file_size": 62123,
            "width": 800,
            "height": 598
           },
           {
            "file_id": "AgADAgAD36sxG-PX0UvQSXIn9rccdw-ACA4ABAEAAwIAA3kAAyTcBAABFgQ",
            "file_unique_id":"",
            "file_size": 75245,
            "width": 962,
            "height": 719
           }
          ]
         }"#;
        let message = from_str::<Message>(json);
        assert!(message.is_ok());
    }

    /// Regression test for <https://github.com/teloxide/teloxide/issues/419>
    #[test]
    fn issue_419() {
        let json = r#"{
            "message_id": 1,
            "from": {
                "id": 1087968824,
                "is_bot": true,
                "first_name": "Group",
                "username": "GroupAnonymousBot"
            },
            "author_signature": "TITLE2",
            "sender_chat": {
                "id": -1001160242915,
                "title": "a",
                "type": "supergroup"
            },
            "chat": {
                "id": -1001160242915,
                "title": "a",
                "type": "supergroup"
            },
            "forward_origin": {
                "type": "chat",
                "date": 1640359544,
                "sender_chat": {
                    "id": -1001160242915,
                    "title": "a",
                    "type": "supergroup"
                },
                "author_signature": "TITLE"
            },
            "date": 1640359576,
            "text": "text"
        }"#;

        // Anonymous admin with title "TITLE2" forwards a message from anonymous
        // admin with title "TITLE" with text "a", everything is happening in
        // the same group.
        let message: Message = serde_json::from_str(json).unwrap();

        let group = Chat {
            id: ChatId(-1001160242915),
            kind: ChatKind::Public(ChatPublic {
                title: Some("a".to_owned()),
                kind: PublicChatKind::Supergroup(PublicChatSupergroup {
                    username: None,
                    is_forum: false,
                    is_direct_messages: false,
                }),
            }),
        };

        assert!(message.from.as_ref().unwrap().is_anonymous());
        assert_eq!(message.author_signature().unwrap(), "TITLE2");
        assert_eq!(message.sender_chat.as_ref().unwrap(), &group);
        assert_eq!(&message.chat, &group);
        assert_eq!(message.forward_from_chat().unwrap(), &group);
        assert_eq!(message.forward_author_signature().unwrap(), "TITLE");
        assert!(message.forward_date().is_some());
        assert_eq!(message.text().unwrap(), "text");
    }

    /// Regression test for <https://github.com/teloxide/teloxide/issues/427>
    #[test]
    fn issue_427() {
        let old = ChatId(-599075523);
        let new = ChatId(-1001555296434);

        // Migration to a supergroup
        let json = r#"{"chat":{"all_members_are_administrators":false,"id":-599075523,"title":"test","type":"group"},"date":1629404938,"from":{"first_name":"nullptr","id":729497414,"is_bot":false,"language_code":"en","username":"hex0x0000"},"message_id":16,"migrate_to_chat_id":-1001555296434}"#;
        let message: Message = from_str(json).unwrap();

        assert_eq!(message.chat.id, old);
        assert_eq!(message.chat_migration(), Some(&ChatMigration::To { chat_id: new }));
        assert_eq!(message.migrate_to_chat_id(), Some(&new));

        // The user who initialized the migration
        assert!(message.from.is_some());

        // Migration from a common group
        let json = r#"{"chat":{"id":-1001555296434,"title":"test","type":"supergroup"},"date":1629404938,"from":{"first_name":"Group","id":1087968824,"is_bot":true,"username":"GroupAnonymousBot"},"message_id":1,"migrate_from_chat_id":-599075523,"sender_chat":{"id":-1001555296434,"title":"test","type":"supergroup"}}"#;
        let message: Message = from_str(json).unwrap();

        assert_eq!(message.chat.id, new);
        assert_eq!(message.chat_migration(), Some(&ChatMigration::From { chat_id: old }));
        assert_eq!(message.migrate_from_chat_id(), Some(&old));

        // Anonymous bot
        assert!(message.from.is_some());

        // The chat to which the group migrated
        assert!(message.sender_chat.is_some());
    }

    /// Regression test for <https://github.com/teloxide/teloxide/issues/481>
    #[test]
    fn issue_481() {
        let json = r#"
{
  "message_id": 0,
  "date": 0,
  "location": {
   "latitude": 0.0,
   "longitude": 0.0
  },
  "chat": {
   "id": 0,
   "first_name": "f",
   "type": "private"
  },
  "venue": {
   "location": {
    "latitude": 0.0,
    "longitude": 0.0,
    "live_period": 900
   },
   "title": "Title",
   "address": "Address",
   "foursquare_id": "some_foursquare_id"
  }
 }
"#;
        let message: Message = from_str(json).unwrap();
        assert_eq!(
            message.venue().unwrap(),
            &Venue {
                location: Location {
                    longitude: 0.0,
                    latitude: 0.0,
                    horizontal_accuracy: None,
                    live_period: Some(900.into()),
                    heading: None,
                    proximity_alert_radius: None
                },
                title: "Title".to_owned(),
                address: "Address".to_owned(),
                foursquare_id: Some("some_foursquare_id".to_owned()),
                foursquare_type: None,
                google_place_id: None,
                google_place_type: None,
            }
        )
    }

    /// Regression test for <https://github.com/teloxide/teloxide/issues/475>
    #[test]
    fn issue_475() {
        let json = r#"{"message_id":198295,"from":{"id":1087968824,"is_bot":true,"first_name":"Group","username":"GroupAnonymousBot"},"sender_chat":{"id":-1001331354980,"title":"C++ Together 2.0","username":"cpptogether","type":"supergroup"},"chat":{"id":-1001331354980,"title":"C++ Together 2.0","username":"cpptogether","type":"supergroup"},"date":1638236631,"video_chat_started":{}}"#;

        let message: Message = serde_json::from_str(json).unwrap();

        assert!(matches!(message.kind, MessageKind::VideoChatStarted { .. }));

        // FIXME(waffle): it seems like we are losing `sender_chat` in some
        // cases inclusing this
        // assert!(message.sender_chat().is_some());
    }

    #[test]
    fn parse_caption_entities() {
        let json = r#"
        {
            "message_id": 3460,
            "from": {
              "id": 27433968,
              "is_bot": false,
              "first_name": "Crax | rats addict",
              "username": "tacocrasco",
              "language_code": "en"
            },
            "chat": {
              "id": 27433968,
              "first_name": "Crax | rats addict",
              "username": "tacocrasco",
              "type": "private"
            },
            "date": 1655671349,
            "photo": [
              {
                "file_id": "AgACAgQAAxkBAAINhGKvijUVSn2i3980bQIIc1fqWGNCAAJpvDEbEmaBUfuA43fR-BnlAQADAgADcwADJAQ",
                "file_unique_id": "AQADabwxGxJmgVF4",
                "file_size": 2077,
                "width": 90,
                "height": 90
              },
              {
                "file_id": "AgACAgQAAxkBAAINhGKvijUVSn2i3980bQIIc1fqWGNCAAJpvDEbEmaBUfuA43fR-BnlAQADAgADbQADJAQ",
                "file_unique_id": "AQADabwxGxJmgVFy",
                "file_size": 27640,
                "width": 320,
                "height": 320
              },
              {
                "file_id": "AgACAgQAAxkBAAINhGKvijUVSn2i3980bQIIc1fqWGNCAAJpvDEbEmaBUfuA43fR-BnlAQADAgADeAADJAQ",
                "file_unique_id": "AQADabwxGxJmgVF9",
                "file_size": 99248,
                "width": 800,
                "height": 800
              },
              {
                "file_id": "AgACAgQAAxkBAAINhGKvijUVSn2i3980bQIIc1fqWGNCAAJpvDEbEmaBUfuA43fR-BnlAQADAgADeQADJAQ",
                "file_unique_id": "AQADabwxGxJmgVF-",
                "file_size": 162061,
                "width": 1280,
                "height": 1280
              }
            ],
            "caption": "www.example.com",
            "caption_entities": [
              {
                "offset": 0,
                "length": 15,
                "type": "url"
              }
            ]
        }"#;

        let message: Message = serde_json::from_str(json).unwrap();
        let entities = message.parse_caption_entities();
        assert!(entities.is_some());

        let entities = entities.unwrap();
        assert!(!entities.is_empty());
        assert_eq!(entities[0].kind().clone(), MessageEntityKind::Url);
    }

    #[test]
    fn topic_created() {
        let json = r#"{
            "chat":{"id":-1001847508954,"is_forum":true,"title":"twest","type":"supergroup"},
            "date":1675229139,
            "forum_topic_created":{
                "icon_color":9367192,
                "icon_custom_emoji_id":"5312536423851630001",
                "name":"???"
            },
            "from":{
                "first_name":"вафель'",
                "id":1253681278,
                "is_bot":false,
                "language_code":"en",
                "username":"wafflelapkin"
            },
            "is_topic_message":true,
            "message_id":4,
            "message_thread_id":4
        }"#;

        let message: Message = serde_json::from_str(json).unwrap();
        // https://github.com/teloxide/teloxide/issues/945
        assert!(message.from.is_some());
    }

    #[test]
    fn topic_message() {
        let json = r#"{"chat":{"id":-1001847508954,"is_forum":true,"title":"twest","type":"supergroup"},"date":1675229140,"from":{"first_name":"вафель'","id":1253681278,"is_bot":false,"language_code":"en","username":"wafflelapkin"},"is_topic_message":true,"message_id":5,"message_thread_id":4,"reply_to_message":{"chat":{"id":-1001847508954,"is_forum":true,"title":"twest","type":"supergroup"},"date":1675229139,"forum_topic_created":{"icon_color":9367192,"icon_custom_emoji_id":"5312536423851630001","name":"???"},"from":{"first_name":"вафель'","id":1253681278,"is_bot":false,"language_code":"en","username":"wafflelapkin"},"is_topic_message":true,"message_id":4,"message_thread_id":4},"text":"blah"}"#;

        let _: Message = serde_json::from_str(json).unwrap();
    }

    /// Regression test for <https://github.com/teloxide/teloxide/issues/873>
    #[test]
    fn empty_message() {
        let json = r#"{"chat": {"first_name": "FN", "id": 1234567890, "type": "private"}, "date": 0, "message_id": 875400}"#;

        let msg: Message = serde_json::from_str(json).unwrap();
        assert_matches!(msg.kind, MessageKind::Empty {})
    }

    #[test]
    fn issue_874() {
        let json = r#"{
            "chat": {
                "id": -1001840751935,
                "is_forum": true,
                "title": "AI",
                "type": "supergroup"
            },
            "date": 1682191229,
            "forum_topic_closed": {},
            "from": {
                "first_name": "Владислав",
                "id": 112455916,
                "is_bot": false,
                "language_code": "en",
                "username": "scv977"
            },
            "message_id": 62
        }"#;

        let _: Message = serde_json::from_str(json).unwrap();
    }

    #[test]
    fn giveaway() {
        let json = r#"{
            "message_id": 27,
            "sender_chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "date": 1721162577,
            "giveaway": {
                "chats": [
                    {
                        "id": -1002236736395,
                        "title": "Test",
                        "type": "channel"
                    }
                ],
                "winners_selection_date": 1721162701,
                "winner_count": 1,
                "has_public_winners": true,
                "premium_subscription_month_count": 6
            }
        }"#;
        let message: Message = from_str(json).unwrap();
        assert_eq!(
            message.giveaway().unwrap(),
            &Giveaway {
                chats: vec![Chat {
                    id: ChatId(-1002236736395),
                    kind: ChatKind::Public(ChatPublic {
                        title: Some("Test".to_owned()),
                        kind: PublicChatKind::Channel(PublicChatChannel { username: None }),
                    }),
                }],
                winners_selection_date: DateTime::from_timestamp(1721162701, 0).unwrap(),
                winner_count: 1,
                only_new_members: false,
                has_public_winners: true,
                prize_description: None,
                country_codes: None,
                prize_star_count: None,
                premium_subscription_month_count: Some(6)
            }
        )
    }

    #[test]
    fn giveaway_created() {
        let json = r#"{
            "message_id": 27,
            "sender_chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "date": 1721162577,
            "giveaway_created": {}
        }"#;
        let message: Message = from_str(json).unwrap();
        assert_eq!(message.giveaway_created().unwrap(), &GiveawayCreated { prize_star_count: None })
    }

    #[test]
    fn giveaway_completed() {
        let json = r#"{
            "message_id": 27,
            "sender_chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "date": 1721162577,
            "giveaway_completed": {
                "winner_count": 0,
                "unclaimed_prize_count": 1,
                "giveaway_message": {
                    "message_id": 24,
                    "sender_chat": {
                        "id": -1002236736395,
                        "title": "Test",
                        "type": "channel"
                    },
                    "chat": {
                        "id": -1002236736395,
                        "title": "Test",
                        "type": "channel"
                    },
                    "date": 1721161230,
                    "giveaway": {
                        "chats": [
                            {
                                "id": -1002236736395,
                                "title": "Test",
                                "type": "channel"
                            }
                        ],
                        "winners_selection_date": 1721162701,
                        "winner_count": 1,
                        "has_public_winners": true,
                        "premium_subscription_month_count": 6
                    }
                }
            }
        }"#;
        let message: Message = from_str(json).unwrap();
        let completed = message.giveaway_completed().unwrap();
        assert_eq!(completed.winner_count, 0);
        assert_eq!(completed.unclaimed_prize_count, Some(1));
        assert!(!completed.is_star_giveaway);

        let giveaway_message = completed.giveaway_message.as_ref().unwrap();
        assert_eq!(giveaway_message.id, MessageId(24));
        assert_eq!(giveaway_message.date, DateTime::from_timestamp(1721161230, 0).unwrap());
        assert_eq!(giveaway_message.chat.id, ChatId(-1002236736395));

        let giveaway = giveaway_message.giveaway().unwrap();
        assert_eq!(giveaway.winner_count, 1);
        assert!(giveaway.has_public_winners);
        assert_eq!(giveaway.premium_subscription_month_count, Some(6));
    }

    #[test]
    fn giveaway_winners() {
        let json = r#"{
            "message_id": 28,
            "sender_chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "date": 1721162702,
            "reply_to_message": {
                "message_id": 27,
                "sender_chat": {
                    "id": -1002236736395,
                    "title": "Test",
                    "type": "channel"
                },
                "chat": {
                    "id": -1002236736395,
                    "title": "Test",
                    "type": "channel"
                },
                "date": 1721162577,
                "giveaway": {
                    "chats": [
                        {
                            "id": -1002236736395,
                            "title": "Test",
                            "type": "channel"
                        }
                    ],
                    "winners_selection_date": 1721162701,
                    "winner_count": 1,
                    "has_public_winners": true,
                    "premium_subscription_month_count": 6
                }
            },
            "giveaway_winners": {
                "chat": {
                    "id": -1002236736395,
                    "title": "Test",
                    "type": "channel"
                },
                "giveaway_message_id": 27,
                "winners_selection_date": 1721162701,
                "premium_subscription_month_count": 6,
                "winner_count": 1,
                "winners": [
                    {
                        "id": 1459074222,
                        "is_bot": false,
                        "first_name": "shadowchain",
                        "username": "shdwchn10"
                    }
                ]
            }
        }"#;
        let message: Message = from_str(json).unwrap();
        assert_eq!(
            message.giveaway_winners().expect("Failed to get GiveawayWinners from Message!"),
            &GiveawayWinners {
                chat: Chat {
                    id: ChatId(-1002236736395),
                    kind: ChatKind::Public(ChatPublic {
                        title: Some("Test".to_owned()),
                        kind: PublicChatKind::Channel(PublicChatChannel { username: None }),
                    }),
                },
                giveaway_message_id: MessageId(27),
                winners_selection_date: DateTime::from_timestamp(1721162701, 0).unwrap(),
                winner_count: 1,
                winners: vec![User {
                    id: UserId(1459074222),
                    is_bot: false,
                    first_name: "shadowchain".to_owned(),
                    last_name: None,
                    username: Some("shdwchn10".to_owned()),
                    language_code: None,
                    is_premium: false,
                    added_to_attachment_menu: false,
                }],
                additional_chat_count: None,
                premium_subscription_month_count: Some(6),
                unclaimed_prize_count: None,
                only_new_members: false,
                was_refunded: false,
                prize_star_count: None,
                prize_description: None
            }
        )
    }

    #[test]
    fn paid_message_price_changed() {
        let json = r#"{
            "message_id": 27,
            "sender_chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "date": 1721162577,
            "paid_message_price_changed": {"paid_message_star_count": 1234}
        }"#;
        let message: Message = from_str(json).unwrap();
        assert_eq!(
            message.paid_message_price_changed().unwrap(),
            &PaidMessagePriceChanged { paid_message_star_count: 1234 }
        )
    }

    #[test]
    fn suggested_post_approved() {
        let json = r#"{
            "message_id": 27,
            "sender_chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "date": 1721162577,
            "suggested_post_approved": {
                "price": {
                    "currency": "XTR",
                    "amount": 5
                },
                "send_date": 0
            }
        }"#;
        let message: Message = from_str(json).unwrap();
        assert_eq!(
            message.suggested_post_approved().unwrap(),
            &SuggestedPostApproved {
                suggested_post_message: None,
                price: Some(SuggestedPostPrice { currency: "XTR".to_owned(), amount: 5 }),
                send_date: DateTime::from_timestamp(0, 0).unwrap()
            }
        )
    }

    #[test]
    fn suggested_post_approval_failed() {
        let json = r#"{
            "message_id": 27,
            "sender_chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "date": 1721162577,
            "suggested_post_approval_failed": {
                "price": {
                    "currency": "XTR",
                    "amount": 5
                }
            }
        }"#;
        let message: Message = from_str(json).unwrap();
        assert_eq!(
            message.suggested_post_approval_failed().unwrap(),
            &SuggestedPostApprovalFailed {
                suggested_post_message: None,
                price: SuggestedPostPrice { currency: "XTR".to_owned(), amount: 5 },
            }
        )
    }

    #[test]
    fn suggested_post_declined() {
        let json = r#"{
            "message_id": 27,
            "sender_chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "date": 1721162577,
            "suggested_post_declined": {
                "comment": "Test"
            }
        }"#;
        let message: Message = from_str(json).unwrap();
        assert_eq!(
            message.suggested_post_declined().unwrap(),
            &SuggestedPostDeclined {
                suggested_post_message: None,
                comment: Some("Test".to_owned())
            }
        )
    }

    #[test]
    fn suggested_post_paid() {
        let json = r#"{
            "message_id": 27,
            "sender_chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "date": 1721162577,
            "suggested_post_paid": {
                "currency": "XTR"
            }
        }"#;
        let message: Message = from_str(json).unwrap();
        assert_eq!(
            message.suggested_post_paid().unwrap(),
            &SuggestedPostPaid {
                suggested_post_message: None,
                currency: "XTR".to_string(),
                amount: None,
                star_amount: None,
            }
        )
    }

    #[test]
    fn suggested_post_refunded() {
        let json = r#"{
            "message_id": 27,
            "sender_chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "date": 1721162577,
            "suggested_post_refunded": {
                "reason": "post_deleted"
            }
        }"#;
        let message: Message = from_str(json).unwrap();
        assert_eq!(
            message.suggested_post_refunded().unwrap(),
            &SuggestedPostRefunded {
                suggested_post_message: None,
                reason: SuggestedPostRefundReason::PostDeleted
            }
        )
    }

    #[test]
    fn gift_info() {
        let json = r#"{
            "message_id": 27,
            "sender_chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "date": 1721162577,
            "gift": {
                "gift": {
                    "id": "1234",
                    "sticker": {
                        "width": 512,
                        "height": 512,
                        "emoji": "😡",
                        "set_name": "AdvenTimeAnim",
                        "is_animated": true,
                        "is_video": false,
                        "type": "regular",
                        "thumbnail": {
                            "file_id": "AAMCAgADGQEAARIt0GMwiZ6n4nRbxdpM3pL8vPX6PVAhAAIjAAOw0PgMaabKAcaXKCABAAdtAAMpBA",
                            "file_unique_id": "AQADIwADsND4DHI",
                            "file_size": 4118,
                            "width": 128,
                            "height": 128
                        },
                        "file_id": "CAACAgIAAxkBAAESLdBjMImep-J0W8XaTN6S_Lz1-j1QIQACIwADsND4DGmmygHGlyggKQQ",
                        "file_unique_id": "AgADIwADsND4DA",
                        "file_size": 16639
                    },
                    "star_count": 10
                }
            }
        }"#;
        let message: Message = from_str(json).unwrap();
        assert_eq!(message.gift_info().unwrap().gift.id, "1234".into())
    }

    #[test]
    fn unique_gift_info() {
        let json = r#"{
            "message_id": 27,
            "sender_chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "date": 1721162577,
            "unique_gift": {
                "gift": {
                    "base_name": "name",
                    "gift_id": "gift_id",
                    "name": "name",
                    "number": 123,
                    "model": {
                        "name": "name",
                        "sticker": {
                            "file_id": "CAACAgIAAxUAAWMwcTidRlq7bai-xUkcHQLa6vgJAALZBwACwRieC1FFIeQlHsPdKQQ",
                            "file_unique_id": "AgAD2QcAAsEYngs",
                            "file_size": 25734,
                            "width": 463,
                            "height": 512,
                            "type": "regular",
                            "premium_animation": null,
                            "is_animated": false,
                            "is_video": false,
                            "needs_repainting": false
                        },
                        "rarity_per_mille": 123
                    },
                    "symbol": {
                        "name": "name",
                        "sticker": {
                            "file_id": "CAACAgIAAxUAAWMwcTidRlq7bai-xUkcHQLa6vgJAALZBwACwRieC1FFIeQlHsPdKQQ",
                            "file_unique_id": "AgAD2QcAAsEYngs",
                            "file_size": 25734,
                            "width": 463,
                            "height": 512,
                            "type": "regular",
                            "premium_animation": null,
                            "is_animated": false,
                            "is_video": false,
                            "needs_repainting": false
                        },
                        "rarity_per_mille": 123
                    },
                    "backdrop": {
                        "name": "name",
                        "colors": {
                            "center_color": 0,
                            "edge_color": 0,
                            "symbol_color": 0,
                            "text_color": 0
                        },
                        "rarity_per_mille": 123
                    }
                },
                "origin": "resale"
            }
        }"#;
        let message: Message = from_str(json).unwrap();
        assert_eq!(message.unique_gift_info().unwrap().origin, UniqueGiftOrigin::Resale);
        assert_eq!(message.unique_gift_info().unwrap().gift.name, "name");
        assert_eq!(message.unique_gift_info().unwrap().gift.backdrop.rarity_per_mille, 123);
    }

    #[test]
    fn chat_boost_added() {
        let json = r#"{
            "message_id": 28,
            "sender_chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "chat": {
                "id": -1002236736395,
                "title": "Test",
                "type": "channel"
            },
            "date": 1721162702,
            "boost_added": {
                "boost_count": 4
            }
        }"#;
        let message: Message = from_str(json).unwrap();
        assert_eq!(
            message.boost_added().expect("Failed to get ChatBoostAdded from Message!"),
            &ChatBoostAdded { boost_count: 4 }
        )
    }

    #[test]
    fn effect_id() {
        let json = r#"{
            "message_id": 139,
            "from": {
                "id": 1459074222,
                "is_bot": false,
                "first_name": "shadowchain",
                "username": "shdwchn10",
                "language_code": "en",
                "is_premium": true
            },
            "chat": {
                "id": 1459074222,
                "first_name": "shadowchain",
                "username": "shdwchn10",
                "type": "private"
            },
            "date": 1739038521,
            "text": "El Psy Kongroo",
            "effect_id": "5123233223429587601"
        }"#;
        let message: Message = from_str(json).unwrap();
        assert_eq!(message.effect_id().unwrap().to_string(), "5123233223429587601")
    }

    #[test]
    fn rich_message_response_and_ephemeral_ids_deserialize() {
        let json = r#"{
            "message_id": 42,
            "date": 0,
            "chat": {"id": 1, "type": "private", "first_name": "receiver"},
            "receiver_user": {"id": 7, "is_bot": false, "first_name": "receiver"},
            "ephemeral_message_id": 99,
            "rich_message": {"blocks": []}
        }"#;

        let message: Message = from_str(json).unwrap();
        assert_eq!(message.ephemeral_message_id, Some(99));
        assert_eq!(message.receiver_user.as_ref().map(|user| user.id.0), Some(7));
        assert!(matches!(
            message.kind,
            MessageKind::Common(MessageCommon {
                media_kind: MediaKind::RichMessage(MediaRichMessage {
                    rich_message: RichMessage { ref blocks, .. },
                }),
                ..
            }) if blocks.is_empty()
        ));
    }

    #[test]
    fn show_caption_above_media() {
        let json = r#"{
            "message_id": 140,
            "from": {
                "id": 1459074222,
                "is_bot": false,
                "first_name": "shadowchain",
                "username": "shdwchn10",
                "language_code": "en",
                "is_premium": true
            },
            "chat": {
                "id": 1459074222,
                "first_name": "shadowchain",
                "username": "shdwchn10",
                "type": "private"
            },
            "date": 1739041615,
            "photo": [
                {
                    "file_id": "AgACAgIAAxkBAAOMZ6erTx2-IA9WEXr4NkeUY5AjdvQAArTxMRtfc0FJ1gKSaUEGAfMBAAMCAANzAAM2BA",
                    "file_unique_id": "AQADtPExG19zQUl4",
                    "file_size": 322,
                    "width": 59,
                    "height": 90
                },
                {
                    "file_id": "AgACAgIAAxkBAAOMZ6erTx2-IA9WEXr4NkeUY5AjdvQAArTxMRtfc0FJ1gKSaUEGAfMBAAMCAANtAAM2BA",
                    "file_unique_id": "AQADtPExG19zQUly",
                    "file_size": 358,
                    "width": 82,
                    "height": 125
                }
            ],
            "caption": "El Psy Kongroo",
            "show_caption_above_media": true
        }"#;
        let message: Message = from_str(json).unwrap();
        assert!(message.show_caption_above_media())
    }
}

/// A message with an HTML widget.
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MediaWidget {
    pub widget: crate::types::Widget,
    pub caption: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub caption_entities: Vec<MessageEntity>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub show_caption_above_media: bool,
}

/// A service message about a TON wallet transfer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessageTonWalletTransfer {
    pub ton_wallet_transfer: crate::types::TonWalletTransfer,
}

/// A service message about using a link waiving paid messages.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MessagePaidMessagesWaived {
    pub paid_messages_waived: crate::types::PaidMessagesWaived,
}
