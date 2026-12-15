use serde_json::json;
use teloxide_core::types::{ExternalReplyInfoKind, MessageEntityKind, MessageOrigin, Update, UpdateKind};

/// Builds only bounded, synthetic Bot API messages. The selector's two low bits choose the
/// documented forward origin; the next three bits toggle signature, caption, and external reply.
pub(super) fn check(data: &[u8]) {
    let mut bytes = data.iter().copied();
    let selector = bytes.next().unwrap_or_default();
    let kind = selector & 3;
    let salt = u32::from_le_bytes(std::array::from_fn(|_| bytes.next().unwrap_or_default()));
    let name: String = bytes.take(24).map(|byte| char::from(b'a' + byte % 26)).collect();

    let forward_date = 1_700_000_000 + i64::from(salt % 1_000_000);
    let received_date = forward_date + 3;
    let forward_user = (1_u64 << 32) + u64::from(salt);
    let forward_chat = -1_000_000_000_001 - i64::from(salt);
    let actor = 7_u64;
    let destination = 8_i64;
    let channel_post = 1 + i32::from((salt % 1024) as u16);
    let message_id = channel_post + 2048;
    let author = format!("Source {name}");
    let author_signature = (kind >= 2 && selector & 4 != 0).then_some(author.as_str());
    let caption = (selector & 8 != 0).then(|| format!("🦀 Caption {name}"));
    let include_reply = selector & 16 != 0;

    let mut origin = match kind {
        0 => json!({
            "type": "user", "date": forward_date,
            "sender_user": {"id": forward_user, "is_bot": false, "first_name": &author},
        }),
        1 => json!({"type": "hidden_user", "date": forward_date, "sender_user_name": &author}),
        2 => json!({
            "type": "chat", "date": forward_date,
            "sender_chat": {"id": forward_chat, "type": "supergroup", "title": &author},
        }),
        _ => json!({
            "type": "channel", "date": forward_date, "message_id": channel_post,
            "chat": {"id": forward_chat, "type": "channel", "title": &author},
        }),
    };
    if let Some(signature) = author_signature {
        origin["author_signature"] = json!(signature);
    }

    let mut wire = json!({
        "message_id": message_id, "date": received_date,
        "from": {"id": actor, "is_bot": false, "first_name": "Current sender"},
        "chat": {"id": destination, "type": "private", "first_name": "Destination"},
        "forward_origin": origin,
        "photo": [{"file_id": "synthetic-photo", "file_unique_id": "synthetic-unique",
                   "width": 64, "height": 32, "file_size": 1024}],
    });
    if let Some(text) = &caption {
        wire["caption"] = json!(text);
        wire["caption_entities"] = json!([{"type": "bold", "offset": 0, "length": 2}]);
    }
    let reply_date = forward_date + 1;
    let reply_sender = format!("Reply {name}");
    let dice = 1 + (salt % 6) as u8;
    if include_reply {
        wire["external_reply"] = json!({
            "origin": {"type": "hidden_user", "date": reply_date, "sender_user_name": &reply_sender},
            "dice": {"emoji": "🎲", "value": dice},
        });
    }

    // Decode the real public Update wire entry point, not just MessageOrigin's direct derive.
    let bytes = serde_json::to_vec(&json!({"update_id": salt, "message": wire})).unwrap();
    let update: Update = serde_json::from_slice(&bytes).expect("documented forward must decode");
    assert_eq!(update.id.0, salt);
    let UpdateKind::Message(message) = &update.kind else {
        panic!("a forwarded photo must decode as a typed message");
    };
    assert_eq!(message.id.0, message_id);
    assert_eq!(message.from().map(|user| user.id.0), Some(actor));
    assert_eq!(message.chat.id.0, destination);
    assert_eq!(message.date.timestamp(), received_date);
    assert_eq!(message.forward_date().map(|date| date.timestamp()), Some(forward_date));

    match (kind, message.forward_origin()) {
        (0, Some(MessageOrigin::User { sender_user, .. })) => {
            assert_eq!(sender_user.id.0, forward_user);
            assert_eq!(sender_user.first_name, author);
        }
        (1, Some(MessageOrigin::HiddenUser { sender_user_name, .. })) => {
            assert_eq!(sender_user_name, &author);
        }
        (2, Some(MessageOrigin::Chat { sender_chat, .. })) => {
            assert_eq!(sender_chat.id.0, forward_chat);
            assert_eq!(sender_chat.title(), Some(author.as_str()));
        }
        (3, Some(MessageOrigin::Channel { chat, message_id, .. })) => {
            assert_eq!(chat.id.0, forward_chat);
            assert_eq!(chat.title(), Some(author.as_str()));
            assert_eq!(message_id.0, channel_post);
        }
        _ => panic!("a documented forward discriminator must retain its corresponding variant"),
    }
    assert_eq!(message.forward_author_signature(), author_signature);

    let [photo] = message.photo().expect("forwarded photo must retain media") else {
        panic!("expected exactly one photo size");
    };
    assert_eq!((photo.width, photo.height), (64, 32));
    assert_eq!(message.caption(), caption.as_deref());
    if caption.is_some() {
        let entities = message.caption_entities().expect("caption entity must be retained");
        let [entity] = entities else { panic!("expected one caption entity") };
        assert_eq!((entity.offset, entity.length), (0, 2));
        assert_eq!(entity.kind, MessageEntityKind::Bold);
        let entities = message.parse_caption_entities().expect("caption entity must be parsed");
        assert_eq!(entities.first().map(|entity| entity.text()), Some("🦀"));
    }

    if include_reply {
        let reply = message.external_reply().expect("external reply must remain distinct");
        let MessageOrigin::HiddenUser { date, sender_user_name } = &reply.origin else {
            panic!("external reply origin must retain its own discriminator");
        };
        assert_eq!(date.timestamp(), reply_date);
        assert_eq!(sender_user_name, &reply_sender);
        assert!(matches!(reply.kind.as_ref(), Some(ExternalReplyInfoKind::Dice(value)) if value.value == dice));
    } else {
        assert!(message.external_reply().is_none());
    }

    let encoded = serde_json::to_vec(&update).expect("known forwarded update must serialize");
    let decoded: Update = serde_json::from_slice(&encoded).expect("encoded forward must decode");
    assert_eq!(decoded, update);
}
