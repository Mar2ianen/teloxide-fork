//! Regression tests for the `Message` / replied-`Message` dependency-map
//! collision (audit FORK-06).
//!
//! `filter_reply_to_message` injects the replied message under the
//! `Message` type key, replacing the original message injected by
//! `filter_message` (`DependencyMap::insert` overwrites an existing key).
//! Fixtures are minimal decoded wire values, not handwritten model literals.

#[cfg(feature = "typed-reply-filter")]
use std::sync::{Arc, Mutex};

use teloxide::{
    dispatching::{MessageFilterExt, UpdateFilterExt},
    dptree,
    types::{Message, Update},
};

#[cfg(feature = "typed-reply-filter")]
use teloxide::{
    dispatching::ReplyToMessage,
    types::{MessageKind, UpdateKind},
};

const DATE: i64 = 1_569_518_829;

fn chat_json() -> serde_json::Value {
    serde_json::json!({ "id": 1, "type": "private", "first_name": "Tester" })
}

/// A minimal wire text message, optionally replying to another message in
/// the same chat and optionally carrying an external reply (a reply to a
/// message from another chat, which does not populate `reply_to_message`).
fn message_json(id: i32, reply_to_id: Option<i32>, external_reply: bool) -> serde_json::Value {
    let mut message = serde_json::json!({
        "message_id": id,
        "date": DATE,
        "chat": chat_json(),
        "text": "replying",
    });
    if let Some(reply_id) = reply_to_id {
        message["reply_to_message"] = serde_json::json!({
            "message_id": reply_id,
            "date": DATE,
            "chat": chat_json(),
            "text": "replied",
        });
    }
    if external_reply {
        message["external_reply"] = serde_json::json!({
            "origin": {
                "type": "hidden_user",
                "date": DATE,
                "sender_user_name": "hidden",
            }
        });
    }
    message
}

fn update_from_message_json(message: serde_json::Value) -> Update {
    serde_json::from_value(serde_json::json!({ "update_id": 1, "message": message }))
        .expect("the wire fixture must deserialize")
}

#[cfg(feature = "typed-reply-filter")]
type Seen = Arc<Mutex<Option<(i32, i32)>>>;

/// Dispatched through the actual `Update::filter_message` entry: the
/// original message stays under `Message` and the replied one arrives under
/// the typed `ReplyToMessage` wrapper.
#[cfg(feature = "typed-reply-filter")]
#[tokio::test]
async fn reply_filter_injects_both_messages_under_distinct_types() {
    let update = update_from_message_json(message_json(100, Some(50), false));

    let seen: Seen = Arc::default();
    let handler_seen = seen.clone();
    let handler = dptree::entry()
        .chain(Update::filter_message())
        .chain(Message::filter_reply_to_message_typed())
        .endpoint(move |msg: Message, reply: ReplyToMessage| {
            let handler_seen = handler_seen.clone();
            async move { *handler_seen.lock().unwrap() = Some((msg.id.0, reply.0.id.0)) }
        });

    let _ = handler.dispatch(dptree::deps![update]).await;

    let seen = *seen.lock().unwrap();
    assert_eq!(seen, Some((100, 50)), "original under Message, replied under ReplyToMessage");
}

/// A message without any reply metadata does not pass the reply filter.
#[cfg(feature = "typed-reply-filter")]
#[tokio::test]
async fn reply_filter_skips_a_message_without_any_reply() {
    let update = update_from_message_json(message_json(100, None, false));

    let seen: Seen = Arc::default();
    let handler_seen = seen.clone();
    let handler = dptree::entry()
        .chain(Update::filter_message())
        .chain(Message::filter_reply_to_message_typed())
        .endpoint(move |_: Message, _: ReplyToMessage| {
            let handler_seen = handler_seen.clone();
            async move { *handler_seen.lock().unwrap() = Some((0, 0)) }
        });

    let _ = handler.dispatch(dptree::deps![update]).await;

    assert_eq!(*seen.lock().unwrap(), None, "the filter must not match a reply-less message");
}

/// An external reply points at a message from another chat: it must not
/// satisfy the same-chat reply filter, which reads only `reply_to_message`.
#[cfg(feature = "typed-reply-filter")]
#[tokio::test]
async fn reply_filter_skips_an_external_reply() {
    let update = update_from_message_json(message_json(100, None, true));

    let seen: Seen = Arc::default();
    let handler_seen = seen.clone();
    let handler = dptree::entry()
        .chain(Update::filter_message())
        .chain(Message::filter_reply_to_message_typed())
        .endpoint(move |_: Message, _: ReplyToMessage| {
            let handler_seen = handler_seen.clone();
            async move { *handler_seen.lock().unwrap() = Some((0, 0)) }
        });

    let _ = handler.dispatch(dptree::deps![update]).await;

    assert_eq!(*seen.lock().unwrap(), None, "an external reply is distinct from reply_to_message");
}

/// Unknown message content keeps its independently parsed metadata: a
/// message with unrecognized content that carries `reply_to_message` still
/// passes the filter, and the reply is injected under the typed wrapper.
#[cfg(feature = "typed-reply-filter")]
#[tokio::test]
async fn unknown_metadata_carrying_a_reply_is_injected_as_typed() {
    let mut message = message_json(100, Some(50), false);
    message.as_object_mut().unwrap().remove("text");
    message["some_future_content"] = serde_json::json!({ "x": 1 });
    let update = update_from_message_json(message);
    let UpdateKind::Message(original) = &update.kind else { panic!("expected a Message update") };
    assert!(matches!(original.kind, MessageKind::Unknown(_)));

    let seen: Seen = Arc::default();
    let handler_seen = seen.clone();
    let handler = dptree::entry()
        .chain(Update::filter_message())
        .chain(Message::filter_reply_to_message_typed())
        .endpoint(move |msg: Message, reply: ReplyToMessage| {
            let handler_seen = handler_seen.clone();
            async move { *handler_seen.lock().unwrap() = Some((msg.id.0, reply.0.id.0)) }
        });

    let _ = handler.dispatch(dptree::deps![update]).await;

    let seen = *seen.lock().unwrap();
    assert_eq!(
        seen,
        Some((100, 50)),
        "unknown content with reply metadata is projected as a typed reply"
    );
}

/// `Message`-dependent filters chained after the reply filter still resolve
/// the original message: the filter only adds the typed reply dependency and
/// leaves the `Message` dependency untouched.
#[cfg(feature = "typed-reply-filter")]
#[tokio::test]
async fn downstream_message_filters_still_resolve_the_original_message() {
    let update = update_from_message_json(message_json(100, Some(50), false));

    let seen = Arc::new(Mutex::new(None));
    let handler_seen = seen.clone();
    let handler = dptree::entry()
        .chain(Update::filter_message())
        .chain(Message::filter_reply_to_message_typed())
        .chain(Message::filter_text())
        .endpoint(move |msg: Message, reply: ReplyToMessage, text: String| {
            let handler_seen = handler_seen.clone();
            async move { *handler_seen.lock().unwrap() = Some((msg.id.0, reply.0.id.0, text)) }
        });

    let _ = handler.dispatch(dptree::deps![update]).await;

    let seen = seen.lock().unwrap().take();
    assert_eq!(
        seen,
        Some((100, 50, String::from("replying"))),
        "the downstream text filter must observe the original message"
    );
}

#[tokio::test]
async fn legacy_reply_filter_still_injects_the_replied_message() {
    let update = update_from_message_json(message_json(100, Some(50), false));
    let handler = dptree::entry()
        .chain(Update::filter_message())
        .chain(Message::filter_reply_to_message())
        .endpoint(|message: Message| async move { message.id.0 });
    let outcome = handler.dispatch(dptree::deps![update]).await;
    assert!(matches!(outcome, std::ops::ControlFlow::Break(50)), "{outcome:?}");
}

#[cfg(all(feature = "typed-reply-filter", feature = "tracing"))]
#[tokio::test]
async fn tracing_preserves_typed_reply_and_fallback_dependencies() {
    use teloxide::dispatching::{UpdateHandler, UpdateHandlerTracingExt};
    use tracing::Span;

    let typed: UpdateHandler<()> = dptree::entry()
        .chain(Update::filter_message())
        .chain(Message::filter_reply_to_message_typed())
        .chain(Message::filter_text())
        .endpoint(|message: Message, reply: ReplyToMessage, text: String, extra: u8| async move {
            assert_eq!(
                (message.id.0, reply.0.id.0, text.as_str(), extra),
                (100, 50, "replying", 7)
            );
            Ok(())
        });
    let seen = |extra: u8| {
        assert_eq!(extra, 7);
        Span::none()
    };

    let fallback = |update: Update, extra: u8| async move {
        let UpdateKind::Message(message) = update.kind else {
            panic!("expected message fixture");
        };
        assert_eq!((message.id.0, extra), (200, 7), "only non-replies reach the fallback");
        Ok(())
    };

    for wrapped in [
        typed.clone().instrument_with(seen),
        typed.instrument_with_async(move |extra: u8| async move { seen(extra) }),
    ] {
        // dptree 0.5.1 copies a terminal child's signature for entry().branch(child).
        // Start with a message predicate so the branch has a continuation.
        let handler =
            dptree::filter(|update: Update| matches!(update.kind, UpdateKind::Message(_)))
                .branch(wrapped)
                .endpoint(fallback);
        for (id, reply) in [(100, Some(50)), (200, None)] {
            let update = update_from_message_json(message_json(id, reply, false));
            let deps = dptree::deps![update, 7_u8];
            dptree::type_check(handler.sig(), &deps, &[]);
            assert_eq!(handler.dispatch(deps).await, std::ops::ControlFlow::Break(Ok(())));
        }
    }
}
