use teloxide_core::types::{InlineQueryResult, InputMessageContent};

#[test]
fn text_content_round_trips_in_ron_struct_syntax() {
    for wire in [
        r#"(message_text:"x")"#,
        r#"(message_text:"x",link_preview_options:Some((is_disabled:true)))"#,
    ] {
        let content: InputMessageContent = ron::from_str(wire).unwrap();
        let serialized = ron::to_string(&content).unwrap();
        assert_eq!(ron::from_str::<InputMessageContent>(&serialized).unwrap(), content);
    }
}

#[test]
fn nested_ron_struct_decodes_in_both_type_orders() {
    let first = r#"{"type":"article","id":"id","title":"t","input_message_content":(message_text:"x")}"#;
    let last = r#"{"id":"id","title":"t","input_message_content":(message_text:"x"),"type":"article"}"#;

    let first: InlineQueryResult = ron::from_str(first).unwrap();
    let last: InlineQueryResult = ron::from_str(last).unwrap();
    let InlineQueryResult::Article(article) = &first else {
        panic!("expected article");
    };
    assert!(matches!(
        &article.input_message_content,
        InputMessageContent::Text(text) if text.message_text == "x"
    ));
    assert_eq!(last, first);
}

#[test]
fn still_rejects_duplicate_ron_identifiers() {
    let wire = r#"(message_text:"first",message_text:"second")"#;
    let error = ron::from_str::<InputMessageContent>(wire).unwrap_err();
    assert!(error.to_string().contains("duplicate decoded JSON object key"), "{error}");
}
