use teloxide_core::types::{
    CustomEmojiId, InputPollOption, InputPollOptionFormatting, MessageEntity, MessageEntityKind,
    ParseMode,
};

fn custom_emoji() -> MessageEntity {
    MessageEntity::new(
        MessageEntityKind::CustomEmoji { custom_emoji_id: CustomEmojiId("id".into()) },
        0,
        2,
    )
}

#[test]
fn json_and_cbor_keep_existing_formatting_and_utf16_spans() {
    for value in [
        InputPollOption::new("choice"),
        InputPollOption::new("choice").text_parse_mode(ParseMode::MarkdownV2),
        InputPollOption::new("choice").text_entities(vec![]),
        InputPollOption::new("🐧").text_entities(vec![custom_emoji()]),
    ] {
        let json = serde_json::to_string(&value).unwrap();
        let mut cbor = Vec::new();
        ciborium::into_writer(&value, &mut cbor).unwrap();

        let json_again: InputPollOption = serde_json::from_str(&json).unwrap();
        assert_eq!(json_again.text, value.text);
        assert_eq!(json_again.formatting, value.formatting);

        let cbor_again: InputPollOption = ciborium::from_reader(cbor.as_slice()).unwrap();
        assert_eq!(cbor_again.text, value.text);
        assert_eq!(cbor_again.formatting, value.formatting);
    }
}

#[test]
fn ron_keeps_the_existing_unquoted_map_and_typed_formats() {
    for (wire, formatting) in [
        (r#"{text:"choice",unused:42}"#, None),
        (
            r#"{text:"choice",text_parse_mode:"MarkdownV2"}"#,
            Some(InputPollOptionFormatting::TextParseMode(ParseMode::MarkdownV2)),
        ),
        // The legacy RON reader treats bare enum names as Unit when buffering.
        (r#"{text:"choice",text_parse_mode:MarkdownV2}"#, None),
        (
            r#"{text:"choice",text_parse_mode:None,text_entities:[]}"#,
            Some(InputPollOptionFormatting::TextEntities(vec![])),
        ),
        (
            r#"{text:"🐧",text_entities:[(type:"custom_emoji",custom_emoji_id:"id",offset:0,length:2)]}"#,
            Some(InputPollOptionFormatting::TextEntities(vec![custom_emoji()])),
        ),
    ] {
        let option: InputPollOption = ron::from_str(wire).unwrap();
        assert_eq!(option.formatting, formatting, "{wire}");
    }
}

#[test]
fn missing_and_null_are_absent_but_an_explicit_empty_list_is_not() {
    for wire in [
        r#"{"text":"choice"}"#,
        r#"{"text":"choice","text_parse_mode":null}"#,
        r#"{"text":"choice","text_entities":null}"#,
        r#"{"text":"choice","text_parse_mode":null,"text_entities":null}"#,
    ] {
        assert!(serde_json::from_str::<InputPollOption>(wire).unwrap().formatting.is_none());
    }
    for wire in [
        r#"{"text":"choice","text_parse_mode":null,"text_entities":[]}"#,
        r#"{"text":"choice","text_entities":[],"text_parse_mode":null}"#,
    ] {
        let option: InputPollOption = serde_json::from_str(wire).unwrap();
        assert_eq!(option.formatting, Some(InputPollOptionFormatting::TextEntities(vec![])));
    }
    for wire in [
        r#"{"text":"choice","text_entities":null,"text_parse_mode":"MarkdownV2"}"#,
        r#"{"text":"choice","text_parse_mode":"MarkdownV2","text_entities":null}"#,
    ] {
        let option: InputPollOption = serde_json::from_str(wire).unwrap();
        assert_eq!(
            option.formatting,
            Some(InputPollOptionFormatting::TextParseMode(ParseMode::MarkdownV2)),
        );
    }
}

#[test]
fn malformed_repeated_or_conflicting_fields_are_read_errors() {
    for wire in [
        r#"{"text":"choice","text_entities":{}}"#,
        r#"{"text":"choice","text_parse_mode":123}"#,
        r#"{"text":"choice","text_entities":[],"text_entities":null}"#,
        r#"{"text":"choice","text_parse_mode":null,"text_parse_mode":"MarkdownV2"}"#,
    ] {
        assert!(serde_json::from_str::<InputPollOption>(wire).is_err(), "{wire}");
    }
    let conflict = r#"{"text":"choice","text_entities":[],"text_parse_mode":"MarkdownV2"}"#;
    let err = serde_json::from_str::<InputPollOption>(conflict).unwrap_err();
    assert!(err.to_string().contains("mutually exclusive"), "{err}");

    // The existing send-only media boundary is unrelated to formatting.
    let media = r#"{"text":"choice","media":null}"#;
    let err = serde_json::from_str::<InputPollOption>(media).unwrap_err();
    assert!(err.to_string().contains("media is not supported"), "{err}");
}
