use serde_json::{json, Value};

fn named<'a>(list: &'a Value, name: &str) -> &'a Value {
    list.as_array().unwrap().iter().find(|item| item["name"] == name).unwrap()
}

fn describes(item: &Value, clauses: &[&str]) {
    let description = item["description"].as_str().unwrap();
    for clause in clauses {
        assert!(description.contains(clause), "{} missing {clause:?}", item["name"]);
    }
}

#[test]
fn callback_query_documents_mode_replacement_and_independent_wire_fields() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/bot-api-10.5/api.html.gz");
    let output = std::process::Command::new("gzip").arg("-dc").arg(path).output().unwrap();
    assert!(output.status.success());
    let html = String::from_utf8(output.stdout).unwrap();
    let parsed = tba_parser::get(&html).unwrap();
    let ir = tba_dom_ir::build_ir(&parsed, &tba_dom_ir::sha256_hex(html.as_bytes())).unwrap();

    let callback = named(&ir["objects"], "CallbackQuery");
    describes(
        callback,
        &[
            "in an inline keyboard or in a rich message",
            "the field message will be present, unless the field inline_message_id is used instead",
            "parameter callback_query_mode of the method setMySettings",
            "message sent via the bot (in inline mode), the field inline_message_id will be \
             present",
            "Exactly one of the fields data or game_short_name will be present",
        ],
    );
    let fields = &callback["fields"];
    let message = named(fields, "message");
    assert_eq!(message["type"]["kind"], "reference");
    assert_eq!(message["type"]["name"], "MaybeInaccessibleMessage");
    let maybe = named(&ir["objects"], "MaybeInaccessibleMessage");
    assert_eq!(maybe["kind"], "elements");
    assert_eq!(
        maybe["elements"],
        json!([
            {"kind": "reference", "name": "Message"},
            {"kind": "reference", "name": "InaccessibleMessage"},
        ])
    );
    let inline_id = named(fields, "inline_message_id");
    describes(
        inline_id,
        &[
            "Can also be present for messages sent by the bot",
            "parameter callback_query_mode of the method setMySettings",
        ],
    );
    for name in ["inline_message_id", "data", "game_short_name"] {
        assert_eq!(named(fields, name)["type"]["kind"], "string");
    }

    let settings = named(&ir["methods"], "setMySettings");
    let mode = named(&settings["args"], "callback_query_mode");
    assert_eq!(mode["required"], false);
    assert_eq!(mode["type"]["kind"], "string");
    assert_eq!(mode["type"]["one_of"], json!(["default", "auto", "inline"]));
    assert_eq!(mode["type"]["default"], Value::Null);
    describes(
        mode,
        &[
            "“default” (the field message is always used and contains an InaccessibleMessage",
            "“auto” (the field inline_message_id is used instead of the field message if the \
             message is inaccessible",
            "the field message can still contain an inaccessible message if the message has just \
             been deleted",
            "“inline” (the field inline_message_id is always used instead of the field message)",
        ],
    );

    // IR describes fields, not a decoder. Compare every documented object's
    // field name/presence to the envelope; there is no separate origin tag.
    let required = ["id", "from", "chat_instance"];
    let independent_optional = ["message", "inline_message_id", "data", "game_short_name"];
    let all_fields = fields.as_array().unwrap();
    assert_eq!(all_fields.len(), required.len() + independent_optional.len());
    for name in required {
        assert_eq!(named(fields, name)["required"], true, "{name}");
    }
    for name in independent_optional {
        let field = named(fields, name);
        assert_eq!(field["required"], false, "{name}");
        assert_eq!(field["type"]["rules"], json!([]), "{name}");
    }

    // Only the optional keys vary in these documented wire examples. The
    // inline-mode and configured ordinary message intentionally share one
    // example: inline_message_id is not an origin indicator.
    let accessible = json!({"message": {"date": 1700000000}, "data": "select"});
    let inaccessible = json!({"message": {"date": 0}, "data": "select"});
    let inline_id_only = json!({"inline_message_id": "opaque-id", "data": "select"});
    let game = json!({"inline_message_id": "opaque-id", "game_short_name": "game"});
    for optional_fields in [&accessible, &inaccessible, &inline_id_only, &game] {
        let keys = optional_fields.as_object().unwrap().keys();
        for key in keys {
            assert_eq!(named(fields, key)["required"], false, "{key}");
        }
    }
}
