//! Regression tests for the `Message` / replied-`Message` dependency-map
//! collision (audit FORK-06).
//!
//! `filter_reply_to_message` used to inject the replied message under the
//! `Message` type key, silently replacing the original message injected by
//! `filter_message` (`DependencyMap::insert` overwrites an existing key).

use std::sync::{Arc, Mutex};

use chrono::DateTime;
use teloxide::{
    dispatching::{MessageFilterExt, UpdateFilterExt},
    dptree,
    types::{
        Chat, ChatId, ChatKind, ChatPrivate, LinkPreviewOptions, MediaKind, MediaText, Message,
        MessageCommon, MessageId, MessageKind, Update, UpdateId, UpdateKind,
    },
};

/// Builds a text message with the given id, optionally replying to another
/// message.
fn message(id: i32, reply_to: Option<Message>) -> Message {
    let date = DateTime::from_timestamp(1_569_518_829, 0).unwrap();
    Message {
        via_bot: None,
        id: MessageId(id),
        thread_id: None,
        from: None,
        sender_chat: None,
        sender_tag: None,
        is_topic_message: false,
        is_paid_post: false,
        suggested_post_info: None,
        sender_business_bot: None,
        receiver_user: None,
        ephemeral_message_id: None,
        date,
        chat: Chat {
            id: ChatId(1),
            kind: ChatKind::Private(ChatPrivate {
                username: None,
                first_name: Some(String::from("Tester")),
                last_name: None,
            }),
        },
        direct_messages_topic: None,
        kind: MessageKind::Common(MessageCommon {
            reply_to_message: reply_to.map(Box::new),
            forward_origin: None,
            external_reply: None,
            quote: None,
            edit_date: None,
            media_kind: MediaKind::Text(MediaText {
                text: String::from("hi"),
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
            reply_to_checklist_task_id: None,
            reply_to_poll_option_id: None,
            guest_query_id: None,
            guest_bot_caller_user: None,
            guest_bot_caller_chat: None,
            reply_to_story: None,
            sender_boost_count: None,
            is_from_offline: false,
            business_connection_id: None,
            api_kwargs: Default::default(),
        }),
    }
}

fn update_from_message(m: Message) -> Update {
    Update { id: UpdateId(1), kind: UpdateKind::Message(m) }
}

type Seen = Arc<Mutex<Option<Message>>>;

/// After `filter_message` + `filter_reply_to_message`, the `Message`
/// dependency must still be the *original* (replying) message: the replied
/// message must not overwrite it in the dependency map.
#[tokio::test]
async fn reply_filter_does_not_shadow_the_original_message() {
    let original = message(100, None);
    let replied = message(50, None);
    let update = update_from_message(message(100, Some(replied)));
    let original_id = original.id;

    let seen: Seen = Arc::default();
    let handler_seen = seen.clone();
    let handler = dptree::entry()
        .filter_map(|update: Update| match update.kind {
            UpdateKind::Message(m) => Some(m),
            _ => None,
        })
        .chain(Message::filter_reply_to_message())
        .endpoint(move |msg: Message| {
            let handler_seen = handler_seen.clone();
            async move { *handler_seen.lock().unwrap() = Some(msg) }
        });

    let _ = handler.dispatch(dptree::deps![update]).await;

    let seen = seen.lock().unwrap().clone().expect("the endpoint must run");
    assert_eq!(seen.id, original_id, "the endpoint must receive the original message");
}

/// Both objects must be injectable at once: the original message under
/// `Message` and the replied message under the typed `ReplyToMessage`
/// wrapper.
#[tokio::test]
async fn reply_filter_injects_both_messages_under_distinct_types() {
    let replied = message(50, None);
    let update = update_from_message(message(100, Some(replied.clone())));

    let seen: Arc<Mutex<Option<(i32, i32)>>> = Arc::default();
    let handler_seen = seen.clone();
    let handler = dptree::entry()
        .chain(Update::filter_message())
        .chain(Message::filter_reply_to_message())
        .endpoint(move |msg: Message, reply: teloxide::dispatching::ReplyToMessage| {
            let handler_seen = handler_seen.clone();
            async move { *handler_seen.lock().unwrap() = Some((msg.id.0, reply.0.id.0)) }
        });

    let _ = handler.dispatch(dptree::deps![update]).await;

    let seen = *seen.lock().unwrap();
    assert_eq!(seen, Some((100, 50)), "original under Message, replied under ReplyToMessage");
}
