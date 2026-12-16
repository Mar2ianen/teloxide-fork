use serde_json::{json, Value};

fn frozen() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/bot-api-10.5/api.html.gz");
    let output = std::process::Command::new("gzip").arg("-dc").arg(path).output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

fn field<'a>(ir: &'a Value, group: &str, list: &str, owner: &str, name: &str) -> &'a Value {
    ir[group].as_array().unwrap().iter().find(|r| r["name"] == owner).unwrap()[list]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == name)
        .unwrap()
}

#[test]
fn frozen_array_lengths_and_order_are_separate_facts() {
    let ir = tba_dom_ir::ir_from_html(&frozen()).unwrap();
    for color in ["light_theme_other_colors", "dark_theme_other_colors"] {
        let f = field(&ir, "objects", "fields", "UniqueGiftColors", color);
        assert_eq!(f["type"]["items"]["kind"], "integer");
        assert_eq!(f["type"]["rules"], json!(["ArrayLength { min: 1, max: 3 }"]));
    }

    for (method, sorted) in [
        ("copyMessages", true),
        ("forwardMessages", true),
        ("deleteMessages", false),
        ("deleteBusinessMessages", false),
    ] {
        let f = field(&ir, "methods", "args", method, "message_ids");
        let mut rules = vec!["ArrayLength { min: 1, max: 100 }"];
        if sorted {
            rules.push("StrictlyIncreasing");
        }
        assert_eq!(f["type"]["items"]["kind"], "integer");
        assert_eq!(f["type"]["rules"], json!(rules), "{method}");
    }
}

#[test]
fn changing_html_bounds_changes_machine_rules_not_element_types() {
    let html = frozen();
    let changed = html
        .replace("1-100 identifiers of messages", "2-99 identifiers of messages")
        .replace("1-3 additional colors", "2-4 additional colors");
    assert_ne!(html, changed);
    let ir = tba_dom_ir::ir_from_html(&changed).unwrap();
    let f = field(&ir, "methods", "args", "copyMessages", "message_ids");
    assert_eq!(f["type"]["items"]["kind"], "integer");
    assert_eq!(
        f["type"]["rules"],
        json!(["ArrayLength { min: 2, max: 99 }", "StrictlyIncreasing"])
    );
    let f = field(&ir, "objects", "fields", "UniqueGiftColors", "light_theme_other_colors");
    assert_eq!(f["type"]["items"]["kind"], "integer");
    assert_eq!(f["type"]["rules"], json!(["ArrayLength { min: 2, max: 4 }"]));
}

#[test]
fn further_ranges_are_exact_and_keep_the_element_type() {
    let ir = tba_dom_ir::ir_from_html(&frozen()).unwrap();
    for (group, list, owner, name, min, max) in [
        ("objects", "fields", "InputChecklist", "tasks", 1, 30),
        ("objects", "fields", "InputSticker", "emoji_list", 1, 20),
        ("objects", "fields", "InputSticker", "keywords", 0, 20),
        ("objects", "fields", "InputRichBlockButtons", "buttons", 1, 8),
        ("methods", "args", "setStickerEmojiList", "emoji_list", 1, 20),
        ("methods", "args", "setStickerKeywords", "keywords", 0, 20),
        ("methods", "args", "createNewStickerSet", "stickers", 1, 50),
        ("methods", "args", "sendMediaGroup", "media", 2, 10),
        ("methods", "args", "sendPoll", "options", 1, 12),
        ("methods", "args", "sendPoll", "country_codes", 0, 12),
    ] {
        let ty = &field(&ir, group, list, owner, name)["type"];
        assert_eq!(ty["kind"], "array", "{owner}.{name}");
        assert_eq!(
            ty["rules"],
            json!([format!("ArrayLength {{ min: {min}, max: {max} }}")]),
            "{owner}.{name}"
        );
    }
}

#[test]
fn maximum_only_and_contextual_rules_do_not_invent_minimums() {
    let ir = tba_dom_ir::ir_from_html(&frozen()).unwrap();
    for (group, list, owner, name, max) in [
        ("methods", "args", "sendPaidMedia", "media", 10),
        ("objects", "fields", "GiveawayWinners", "winners", 100),
        ("methods", "args", "setMyCommands", "commands", 100),
        ("methods", "args", "getCustomEmojiStickers", "custom_emoji_ids", 200),
    ] {
        assert_eq!(
            field(&ir, group, list, owner, name)["type"]["rules"],
            json!([format!("ArrayMaxLength {{ max: {max} }}")]),
            "{owner}.{name}"
        );
    }
    assert_eq!(
        field(&ir, "methods", "args", "setManagedBotAccessSettings", "added_user_ids")["type"]
            ["rules"],
        json!(["ArrayMaxLengthWhen { max: 10, condition: BooleanField { name: \
                \"is_access_restricted\", value: true } }"])
    );
    for method in ["sendInvoice", "createInvoiceLink"] {
        assert_eq!(
            field(&ir, "methods", "args", method, "suggested_tip_amounts")["type"]["rules"],
            json!([
                "ArrayMaxLength { max: 4 }",
                "ArrayItemsGreaterThan { value: 0 }",
                "StrictlyIncreasing",
                "ArrayItemsAtMostField { name: \"max_tip_amount\" }"
            ])
        );
    }
}

#[test]
fn mutations_of_further_bounds_affect_only_applicable_rules() {
    let html = frozen();
    let changed = html
        .replace("must include 2-10 items", "must include 3-9 items")
        .replace("of up to 10 identifiers of users", "of up to 9 identifiers of users")
        .replace("At most 4 suggested tip amounts", "At most 5 suggested tip amounts");
    let ir = tba_dom_ir::ir_from_html(&changed).unwrap();
    assert_eq!(
        field(&ir, "methods", "args", "sendMediaGroup", "media")["type"]["rules"],
        json!(["ArrayLength { min: 3, max: 9 }"])
    );
    assert_eq!(
        field(&ir, "methods", "args", "setManagedBotAccessSettings", "added_user_ids")["type"]
            ["rules"],
        json!(["ArrayMaxLengthWhen { max: 9, condition: BooleanField { name: \
                \"is_access_restricted\", value: true } }"])
    );
    assert_eq!(
        field(&ir, "methods", "args", "sendInvoice", "suggested_tip_amounts")["type"]["rules"][0],
        "ArrayMaxLength { max: 5 }"
    );
}

#[test]
fn invoice_tip_documentation_covers_all_three_shapes() {
    let ir = tba_dom_ir::ir_from_html(&frozen()).unwrap();
    for (group, fields, name) in [
        ("methods", "args", "sendInvoice"),
        ("methods", "args", "createInvoiceLink"),
        ("objects", "fields", "InputInvoiceMessageContent"),
    ] {
        let max = field(&ir, group, fields, name, "max_tip_amount");
        assert_eq!(max["required"], false, "{name}");
        assert_eq!(max["type"]["kind"], "integer", "{name}");
        assert_eq!(max["type"]["default"], 0, "{name}");
        // No range inferred from the number in the currency example.
        assert_eq!(max["type"]["max"], Value::Null, "{name}");
        assert_eq!(max["type"]["min"], Value::Null, "{name}");
        assert!(
            max["description"]
                .as_str()
                .unwrap()
                .contains("Not supported for payments in Telegram Stars."),
            "{name}"
        );

        let tips = field(&ir, group, fields, name, "suggested_tip_amounts");
        assert_eq!(tips["required"], false, "{name}");
        assert_eq!(tips["type"]["items"]["kind"], "integer", "{name}");
        assert_eq!(tips["type"]["items"]["max"], Value::Null, "{name}");
        assert_eq!(
            tips["type"]["rules"],
            json!([
                "ArrayMaxLength { max: 4 }",
                "ArrayItemsGreaterThan { value: 0 }",
                "StrictlyIncreasing",
                "ArrayItemsAtMostField { name: \"max_tip_amount\" }",
            ]),
            "{name}"
        );
    }
}

#[test]
fn response_cardinalities_distinguish_emoji_count_and_per_photo_sizes() {
    fn check(ir: &Value, emoji_min: u32, emoji_max: u32, sizes_max: u32) {
        let emojis = field(ir, "objects", "fields", "ChatShareThemeEmoji", "emojis");
        assert_eq!(emojis["required"], true);
        assert_eq!(emojis["type"]["items"], json!({"kind":"reference","name":"EmojiType"}));
        assert_eq!(
            emojis["type"]["rules"],
            json!([format!("ArrayLength {{ min: {emoji_min}, max: {emoji_max} }}")])
        );
        let photos = field(ir, "objects", "fields", "UserProfilePhotos", "photos");
        assert_eq!(photos["required"], true);
        assert_eq!(
            photos["type"]["items"],
            json!({"kind":"array","items":{"kind":"reference","name":"PhotoSize"}})
        );
        assert_eq!(
            photos["type"]["rules"],
            json!([format!("ArrayItemsMaxLength {{ max: {sizes_max} }}")])
        );
    }

    let html = frozen();
    let ir = tba_dom_ir::ir_from_html(&html).unwrap();
    check(&ir, 0, 6, 4);
    let modified = html
        .replace("0-6 regular or custom emoji", "1-5 regular or custom emoji")
        .replace("up to 4 sizes each", "up to 3 sizes each");
    assert_ne!(modified, html);
    check(&tba_dom_ir::ir_from_html_unchecked(&modified).unwrap(), 1, 5, 3);

    for fault in [json!({"kind":"reference","name":"PhotoSize"}), json!({"kind":"integer"})] {
        let mut bad = ir.clone();
        let photos = bad["objects"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|o| o["name"] == "UserProfilePhotos")
            .unwrap()["fields"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|f| f["name"] == "photos")
            .unwrap();
        photos["type"]["items"] = fault;
        let (errors, _) = tba_dom_ir::validate_ir(&bad);
        assert!(errors.iter().any(|e| e.code == "E_ARRAY_ITEMS_MAX_LENGTH"), "{errors:?}");
    }
}

#[test]
fn rejects_malformed_outer_array_bounds() {
    let ir = tba_dom_ir::ir_from_html(&frozen()).unwrap();
    for (rule, wrong_type) in [
        ("ArrayLength { min: 7, max: 6 }", false),
        ("ArrayLength { min: -1, max: 6 }", false),
        ("ArrayMaxLength { max: nope }", false),
        ("ArrayMaxLength { max: 6 }", true),
    ] {
        let mut bad = ir.clone();
        let emojis = bad["objects"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|obj| obj["name"] == "ChatShareThemeEmoji")
            .unwrap()["fields"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|field| field["name"] == "emojis")
            .unwrap();
        if wrong_type {
            emojis["type"] = json!({"kind": "string"});
        }
        emojis["type"]["rules"] = json!([rule]);
        let (errors, _) = tba_dom_ir::validate_ir(&bad);
        assert!(errors.iter().any(|e| e.code == "E_ARRAY_CARDINALITY"), "{rule}: {errors:?}");
    }
}
