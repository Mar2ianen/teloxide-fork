use teloxide_core::types::{MessageEntityKind, Update, UpdateKind};

/// Incoming updates remain usable even when Telegram adds an entity kind.
/// A non-BMP character makes it impossible to accidentally treat the wire
/// offsets as either bytes or Unicode scalars.
#[test]
fn unknown_entity_does_not_discard_update_text_or_neighboring_utf16_ranges() {
    let update: Update = serde_json::from_str(
        r#"{
        "update_id": 41,
        "message": {
            "message_id": 7,
            "date": 1700000000,
            "chat": {"id": 8, "type": "private", "first_name": "Fixture"},
            "text": "a😀β",
            "entities": [
                {"type": "future_kind", "offset": 1, "length": 2, "extra": {"flags": [1, null]}},
                {"type": "bold", "offset": 3, "length": 1}
            ]
        }
    }"#,
    )
    .unwrap();
    let archived = serde_json::to_value(&update).unwrap();
    let reread: Update = serde_json::from_value(archived.clone()).unwrap();
    assert_eq!(serde_json::to_value(reread).unwrap(), archived);
    assert_eq!(
        archived["message"]["entities"][0],
        serde_json::json!({"type":"future_kind","offset":1,"length":2,"extra":{"flags":[1,null]}})
    );
    let UpdateKind::Message(message) = update.kind else {
        panic!("unknown entity must not turn a message update into a fallback");
    };
    assert_eq!(message.text(), Some("a😀β"));
    let entities = message.parse_entities().unwrap();
    assert_eq!(entities.len(), 2);
    let MessageEntityKind::Unknown(kind) = entities[0].kind() else {
        panic!("expected unrecognized kind");
    };
    assert_eq!(kind.tag(), "future_kind");
    assert_eq!(kind.extra()["extra"], serde_json::json!({"flags":[1,null]}));
    assert_eq!(entities[0].text(), "😀");
    assert_eq!(entities[1].kind(), &MessageEntityKind::Bold);
    assert_eq!(entities[1].text(), "β");
}

#[tokio::test]
async fn typed_requests_reject_unknown_message_entities_before_transport() {
    use teloxide_core::{
        payloads::{SendMessageSetters, SendPhotoSetters},
        requests::{Request, Requester},
        types::InputFile,
        Bot, RequestError,
    };

    let entity = serde_json::from_str::<teloxide_core::types::MessageEntity>(
        r#"{"type":"future_kind","offset":0,"length":1,"extension":"stored"}"#,
    )
    .unwrap();
    // A reply from the service cannot be mistaken for a typed serialization
    // rejection.
    let bot = Bot::new("TEST").set_api_url("http://127.0.0.1:9".parse().unwrap());
    let json = bot
        .send_message("x")
        .chat_id(teloxide_core::types::ChatId(1))
        .entities(vec![entity.clone()]);
    assert!(matches!(json.send_ref().await, Err(RequestError::Serialization(_))));

    let multipart = bot
        .send_photo(InputFile::memory(b"fixture".to_vec()))
        .chat_id(teloxide_core::types::ChatId(1))
        .caption("x")
        .caption_entities(vec![entity.clone()]);
    assert!(multipart.send_ref().await.unwrap_err().is_multipart_serialization_error());
    assert!(multipart.send().await.unwrap_err().is_multipart_serialization_error());

    assert_eq!(serde_json::to_value(entity).unwrap()["extension"], "stored");
}

#[test]
fn recognized_entities_preserve_ron_structs_and_maps() {
    use teloxide_core::types::MessageEntity;

    for fixture in [
        r#"(type:"bold",offset:0,length:1)"#,
        r#"(type:"pre",offset:0,length:1,language:Some("rust"))"#,
        r#"(type:"date_time",offset:0,length:1,unix_time:Some(42),date_time_format:Some("t"))"#,
        r#"(type:"text_link",offset:0,length:1,url:"https://example.test/")"#,
        r#"(type:"text_mention",offset:0,length:1,user:(id:1,is_bot:false,first_name:"fixture"))"#,
    ] {
        let entity = ron::from_str::<MessageEntity>(fixture)
            .unwrap_or_else(|error| panic!("{fixture}: {error}"));
        let map = ron::to_string(&entity).unwrap();
        let reread =
            ron::from_str::<MessageEntity>(&map).unwrap_or_else(|error| panic!("{map}: {error}"));
        assert_eq!(reread, entity);
        let kind = ron::to_string(&entity.kind).unwrap();
        assert_eq!(ron::from_str::<MessageEntityKind>(&kind).unwrap(), entity.kind);
    }
}

#[test]
fn ron_archive_keeps_unknown_tag_range_and_extra_fields() {
    use teloxide_core::types::MessageEntity;
    let input = r#"(type:"future_kind",offset:1,length:2,extra:{"flag":true})"#;
    let entity = ron::from_str::<MessageEntity>(input).unwrap();
    let MessageEntityKind::Unknown(kind) = &entity.kind else {
        panic!("expected archive");
    };
    assert_eq!(kind.tag(), "future_kind");
    assert_eq!(kind.extra()["extra"], serde_json::json!({"flag":true}));
    let archived = ron::to_string(&entity).unwrap();
    assert_eq!(ron::from_str::<MessageEntity>(&archived).unwrap(), entity);
}

#[test]
fn conflicting_entity_type_fields_are_not_an_archivable_kind() {
    use teloxide_core::types::MessageEntity;

    let wire = r#"{"type":"bold","offset":0,"length":1,"type":"future_kind"}"#;
    assert!(serde_json::from_str::<MessageEntity>(wire).is_err());
}

#[test]
fn entity_ranges_keep_unsigned_integer_and_required_field_contract() {
    use teloxide_core::types::MessageEntity;

    let zero =
        serde_json::from_str::<MessageEntity>(r#"{"type":"bold","offset":0,"length":0}"#).unwrap();
    assert_eq!((zero.offset, zero.length), (0, 0));

    for fixture in [
        r#"{"type":"bold","length":1}"#,
        r#"{"type":"bold","offset":0}"#,
        r#"{"type":"bold","offset":0,"offset":1,"length":1}"#,
        r#"{"type":"bold","offset":0,"length":1,"length":2}"#,
        r#"{"type":"bold","offset":-0,"length":1}"#,
        r#"{"type":"bold","offset":0,"length":0.0}"#,
    ] {
        assert!(serde_json::from_str::<MessageEntity>(fixture).is_err(), "{fixture}");
    }
}
