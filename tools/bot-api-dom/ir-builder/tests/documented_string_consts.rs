use serde_json::{json, Value};

fn frozen() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/bot-api-10.5/api.html.gz");
    let output = std::process::Command::new("gzip").arg("-dc").arg(path).output().unwrap();
    assert!(output.status.success());
    tba_dom_ir::ir_from_html(std::str::from_utf8(&output.stdout).unwrap()).unwrap()
}

fn field<'a>(ir: &'a Value, owner: &str, name: &str) -> &'a Value {
    ir["objects"].as_array().unwrap().iter().find(|obj| obj["name"] == owner).unwrap()["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|field| field["name"] == name)
        .unwrap()
}

#[test]
fn string_constants_are_not_wire_defaults() {
    let ir = frozen();
    for (owner, name, value) in [
        ("ChatMemberOwner", "status", "creator"),
        ("InputMediaPhoto", "type", "photo"),
        ("RefundedPayment", "currency", "XTR"),
    ] {
        let field = field(&ir, owner, name);
        assert_eq!(field["type"]["const"], value);
        assert!(field["type"]["default"].is_null());
        assert_eq!(field["required"], true);
    }
    let field = field(&ir, "InlineQueryResultGif", "thumbnail_mime_type");
    assert_eq!(field["type"]["default"], "image/jpeg");
    assert!(field["type"]["const"].is_null());
    assert_eq!(field["required"], false);
    let dice = ir["methods"].as_array().unwrap().iter().find(|m| m["name"] == "sendDice").unwrap()
        ["args"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "emoji")
        .unwrap();
    assert_eq!(dice["type"]["default"], "🎲");
    assert!(dice["type"]["const"].is_null());
}

#[test]
fn reject_ambiguous_or_nonstring_const_mutations() {
    let ir = frozen();
    let pointer = ir["objects"]
        .as_array()
        .unwrap()
        .iter()
        .position(|o| o["name"] == "ChatMemberOwner")
        .unwrap();
    let path = format!("/objects/{pointer}/fields");
    let field = ir
        .pointer(&path)
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .position(|f| f["name"] == "status")
        .unwrap();
    let path = format!("{path}/{field}/type");
    for (key, value, code) in [
        ("default", json!("creator"), "E_STRING_CONST_AND_DEFAULT"),
        ("const", json!(1), "E_STRING_CONST_VALUE"),
    ] {
        let mut mutated = ir.clone();
        mutated.pointer_mut(&path).unwrap()[key] = value;
        let (errors, _) = tba_dom_ir::validate_ir(&mutated);
        assert!(errors.iter().any(|d| d.code == code && d.path == path), "{errors:?}");
    }
}

#[test]
fn string_values_need_one_consistent_length_measure() {
    fn has_error(value: Value, min: Value, max: Value, code: &str) -> bool {
        let mut ty = value;
        ty["kind"] = json!("string");
        ty["min_len"] = min;
        ty["max_len"] = max;
        let mut ir = frozen();
        let objects = ir["objects"].as_array_mut().unwrap();
        let i = objects.iter().position(|o| o["name"] == "ChatMemberOwner").unwrap();
        let fields = objects[i]["fields"].as_array_mut().unwrap();
        let j = fields.iter().position(|f| f["name"] == "status").unwrap();
        fields[j]["type"] = ty;
        let (errors, _) = tba_dom_ir::validate_ir(&ir);
        errors.iter().any(|d| d.code == code && d.path == format!("/objects/{i}/fields/{j}/type"))
    }
    for (value, code) in [
        (json!({"const":"😀"}), "E_STRING_CONST_OUT_OF_RANGE"),
        (json!({"default":"😀"}), "E_STRING_DEFAULT_OUT_OF_RANGE"),
        (json!({"one_of":["abc", "😀"]}), "E_STRING_ENUM_OUT_OF_RANGE"),
    ] {
        // 😀 occupies 1 scalar, 2 UTF-16 code units, or 4 UTF-8 bytes.
        assert!(has_error(value.clone(), json!(3), json!(3), code));
        assert!(!has_error(value, json!(2), json!(4), code));
    }
    assert!(has_error(
        json!({"const":"abc"}),
        Value::Null,
        json!(2),
        "E_STRING_CONST_OUT_OF_RANGE"
    ));
    assert!(has_error(json!({"const":""}), json!(1), Value::Null, "E_STRING_CONST_OUT_OF_RANGE"));
}
