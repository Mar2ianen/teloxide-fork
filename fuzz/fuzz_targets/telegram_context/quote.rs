use serde_json::{Value, json};
use teloxide_core::types::{
    MessageEntityRef, MessageId, ReplyParameters, RichText, RichTextBold, TextQuote, Update,
    UpdateKind,
};

const TOKENS: &[&str] = &["a", "Ж", "漢", "😀", "👩‍💻", "e\u{301}", "\n", " ", "🇫🇮"];
const KINDS: &[&str] = &["bold", "italic", "underline", "strikethrough", "spoiler", "custom_emoji"];

pub(crate) fn check(data: &[u8]) {
    let selector = |index| usize::from(data.get(index).copied().unwrap_or_default());
    let prefix = ["", "prefix ", "😀", "😀e\u{301}\n", "👩‍💻 Ж "][selector(0) % 5];
    let before = ["", "😀", "e\u{301}", "漢\n"][selector(1) % 4];
    let suffix: String = data
        .get(5..)
        .unwrap_or_default()
        .iter()
        .take(128)
        .map(|&byte| TOKENS[usize::from(byte) % TOKENS.len()])
        .collect();
    let kind = KINDS[selector(2) % KINDS.len()];
    let marked = if kind == "custom_emoji" {
        "😀".to_owned()
    } else {
        format!("Ж😀{suffix}")
    };
    let text = format!("{before}{marked}{suffix}");
    let position = prefix.encode_utf16().count();
    let offset = before.encode_utf16().count();
    let length = marked.encode_utf16().count();
    let mut entity = json!({"type": kind, "offset": offset, "length": length});
    if kind == "custom_emoji" {
        entity["custom_emoji_id"] = json!("543210987654321");
    }
    let include_entity = selector(3) % 2 == 0;
    let include_manual = selector(4) % 3;
    let entities: Vec<Value> = if include_entity { vec![entity] } else { Vec::new() };
    let mut incoming = json!({"text": text, "position": position});
    if include_entity {
        incoming["entities"] = json!(entities);
    }
    if include_manual != 0 {
        incoming["is_manual"] = json!(include_manual == 1);
    }

    // Exercise the same quote through the update envelope and the standalone
    // type. The original message's offset is not an offset inside the quote.
    let wire = json!({
        "update_id": 41,
        "message": {
            "message_id": 20,
            "date": 1700000000,
            "chat": {"id": 13, "type": "private", "first_name": "Fixture"},
            "text": "reply",
            "reply_to_message": {
                "message_id": 19,
                "date": 1699999999,
                "chat": {"id": 13, "type": "private", "first_name": "Fixture"},
                "text": format!("{prefix}{text} end")
            },
            "quote": incoming
        }
    });
    let update: Update = serde_json::from_slice(&serde_json::to_vec(&wire).unwrap()).unwrap();
    let UpdateKind::Message(message) = update.kind else {
        panic!("generated quote must decode through the message update");
    };
    assert_eq!(message.text(), Some("reply"));
    let quote = message.quote().expect("quote must survive message decoding");
    let standalone: TextQuote = serde_json::from_value(incoming).unwrap();
    assert_eq!(quote, &standalone);
    assert_eq!(quote.text, text);
    assert_eq!(quote.position as usize, position);
    assert_eq!(quote.is_manual, include_manual == 1);
    assert!(quote.rich_texts.is_none());
    assert_eq!(serde_json::to_value(&quote.entities).unwrap(), json!(entities));
    let parsed = MessageEntityRef::parse_checked(&quote.text, &quote.entities).unwrap();
    assert_eq!(parsed.len(), entities.len());
    if let Some(span) = parsed.first() {
        let start = before.len();
        assert_eq!(span.range(), start..start + marked.len());
        assert_eq!(span.text(), marked);
    }

    // Check the outgoing wire names and omission separately. This models a
    // control-plane serialization contract, not live Telegram acceptance.
    let mut reply = ReplyParameters::new(MessageId(19)).quote(text);
    reply.quote_position = Some(quote.position);
    reply.quote_entities = include_entity.then(|| quote.entities.clone());
    let mut expected = json!({
        "message_id": 19,
        "quote": quote.text,
        "quote_position": position
    });
    if include_entity {
        expected["quote_entities"] = json!(entities);
    }
    let encoded = serde_json::to_vec(&reply).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&encoded).unwrap(), expected);
    assert_eq!(serde_json::from_slice::<ReplyParameters>(&encoded).unwrap(), reply);
}

pub(crate) fn check_rich(data: &[u8]) {
    let pick = |i| TOKENS[usize::from(data.get(i).copied().unwrap_or_default()) % TOKENS.len()];
    let earlier_text = pick(0);
    let first = pick(1);
    let last = pick(2);
    let first = format!("{first}😀");
    let last = format!("Ж{last}");
    // Earlier quotable text and its joining LF precede the selected texts.
    let position = earlier_text.encode_utf16().count() + 1;
    let plain = format!("{first}\n{last}");
    let fragments = json!([{"type": "bold", "text": first}, last]);
    let expected = vec![RichTextBold::new(first.as_str()).into(), RichText::Text(last)];
    let incoming = json!({"text": plain, "position": position, "rich_texts": fragments});
    let quote: TextQuote = serde_json::from_slice(&serde_json::to_vec(&incoming).unwrap()).unwrap();
    assert_eq!(quote.text, plain);
    assert_eq!(quote.rich_texts.as_deref(), Some(expected.as_slice()));
    assert_eq!(quote.position as usize, position);

    let mut reply = ReplyParameters::new(MessageId(19)).quote_rich_texts(expected);
    reply.quote_position = Some(quote.position);
    assert_eq!(
        serde_json::to_value(reply).unwrap(),
        json!({"message_id": 19, "quote_rich_texts": fragments, "quote_position": position})
    );
}
