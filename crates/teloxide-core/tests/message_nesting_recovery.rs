use teloxide_core::types::{Message, Update};

fn reply_chain(wraps: usize) -> String {
    let chat = r#"{"id":42,"type":"private","first_name":"F"}"#;
    let mut json = format!(r#"{{"message_id":1,"date":1700000000,"chat":{chat},"text":"leaf"}}"#);
    for outer in 0..wraps {
        json = format!(
            r#"{{"message_id":{},"date":1700000000,"chat":{chat},"text":"reply","reply_to_message":{json}}}"#,
            outer + 2
        );
    }
    json
}

#[test]
fn rejected_nested_messages_do_not_poison_the_next_decode_on_the_same_thread() {
    // Stay within a test process with a constrained thread. An over-depth
    // input may be declined by the JSON parser: do not promise a separate
    // Message limit just from this JSON regression.
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let deep = reply_chain(150);
            let shallow = reply_chain(2);
            let error = serde_json::from_str::<Message>(&deep).unwrap_err();
            assert!(error.is_syntax() || error.is_data(), "{error}");
            let message: Message = serde_json::from_str(&shallow).unwrap();
            assert_eq!(message.id.0, 3);
            let leaf = message.reply_to_message().unwrap().reply_to_message().unwrap();
            assert_eq!(leaf.text(), Some("leaf"));

            // The webhook envelope must not make a truncated Message look
            // successful. The same worker must then accept healthy input.
            let bad_update = format!(r#"{{"update_id":42,"message":{deep}}}"#);
            assert!(serde_json::from_str::<Update>(&bad_update).is_err());
            let good_update = format!(r#"{{"update_id":43,"message":{shallow}}}"#);
            let update: Update = serde_json::from_str(&good_update).unwrap();
            assert_eq!(update.id.0, 43);
            assert!(matches!(update.kind, teloxide_core::types::UpdateKind::Message(_)));
        })
        .unwrap()
        .join()
        .unwrap();
}
