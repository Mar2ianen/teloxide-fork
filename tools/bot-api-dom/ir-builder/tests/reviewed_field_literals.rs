use serde_json::{json, Value};

fn frozen() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/bot-api-10.5/api.html.gz");
    let output = std::process::Command::new("gzip").arg("-dc").arg(path).output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

fn field<'a>(ir: &'a Value, owner: &str, name: &str) -> &'a Value {
    for (owners, fields) in [("objects", "fields"), ("methods", "args")] {
        if let Some(obj) = ir[owners].as_array().unwrap().iter().find(|obj| obj["name"] == owner) {
            return &obj[fields]
                .as_array()
                .unwrap()
                .iter()
                .find(|field| field["name"] == name)
                .unwrap();
        }
    }
    panic!("no field {owner}.{name}");
}

fn ty<'a>(ir: &'a Value, owner: &str, name: &str) -> &'a Value {
    &field(ir, owner, name)["type"]
}

#[test]
fn restores_exact_reviewed_domains_and_omission_defaults() {
    let html = frozen();
    let ir = tba_dom_ir::ir_from_html_unchecked(&html).unwrap();
    let sticker = ty(&ir, "createNewStickerSet", "sticker_type");
    assert_eq!(sticker["one_of"], json!(["regular", "mask", "custom_emoji"]));
    assert_eq!(sticker["default"], "regular");
    assert_eq!(ty(&ir, "sendPoll", "type")["default"], "regular");
    // Wire requiredness is independent of any legacy Rust decoder that
    // accepts an absent date when constructing InaccessibleMessage directly.
    let date = field(&ir, "InaccessibleMessage", "date");
    assert_eq!(date["required"], true);
    assert_eq!(date["type"]["kind"], "integer");
    assert_eq!(date["type"]["one_of"], json!([0]));
    assert!(date["type"]["default"].is_null());
    for owner in ["RichBlockListItem", "InputRichBlockListItem"] {
        assert_eq!(ty(&ir, owner, "type")["one_of"], json!(["a", "A", "i", "I", "1"]));
    }
    for (owner, field) in
        [("VideoQuality", "codec"), ("KeyboardButtonRequestManagedBot", "suggested_username")]
    {
        assert_eq!(ty(&ir, owner, field)["one_of"], json!([]));
    }
}

#[test]
fn reviewed_domains_follow_the_documentation_not_a_constants_table() {
    let html = frozen();
    let mutated = html
        .replace(
            "By default, a regular sticker set is created.",
            "By default, a mask sticker set is created.",
        )
        .replace(
            "Poll type, “quiz” or “regular”, defaults to “regular”",
            "Poll type, “quiz” or “regular”, defaults to “quiz”",
        )
        .replace(
            "Always 0. The field can be used to differentiate",
            "Always 2. The field can be used to differentiate",
        )
        .replace("“1” for decimal numbers", "“2” for decimal numbers");
    let ir = tba_dom_ir::ir_from_html_unchecked(&mutated).unwrap();
    assert_eq!(ty(&ir, "createNewStickerSet", "sticker_type")["default"], "mask");
    assert_eq!(ty(&ir, "sendPoll", "type")["default"], "quiz");
    assert_eq!(ty(&ir, "InaccessibleMessage", "date")["one_of"], json!([2]));
    for owner in ["RichBlockListItem", "InputRichBlockListItem"] {
        assert_eq!(ty(&ir, owner, "type")["one_of"], json!(["a", "A", "i", "I", "2"]));
    }
}
