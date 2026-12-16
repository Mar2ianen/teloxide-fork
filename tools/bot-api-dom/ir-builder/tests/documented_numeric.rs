use serde_json::{json, Value};

fn frozen() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/bot-api-10.5/api.html.gz");
    let output = std::process::Command::new("gzip").arg("-dc").arg(path).output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

fn project(html: &str) -> Value {
    let parsed = tba_parser::get(html).unwrap();
    tba_dom_ir::build_ir(&parsed, &tba_dom_ir::sha256_hex(html.as_bytes())).unwrap()
}

fn field<'a>(ir: &'a Value, owner: &str, name: &str) -> &'a Value {
    for (group, fields) in [("methods", "args"), ("objects", "fields")] {
        if let Some(record) = ir[group].as_array().unwrap().iter().find(|r| r["name"] == owner) {
            return record[fields].as_array().unwrap().iter().find(|f| f["name"] == name).unwrap();
        }
    }
    panic!("missing {owner}.{name}")
}

#[test]
fn frozen_numeric_contract_is_not_just_prose() {
    let ir = project(&frozen());
    let webhook = &field(&ir, "setWebhook", "max_connections")["type"];
    assert_eq!(
        webhook["rules"],
        json!(["IntegerRangeWhen { min: 1, max: 100, condition: HostedBotApi }"])
    );
    assert_eq!(webhook["default"], 40);
    assert!(webhook["max"].is_null(), "the hosted cap is not a local-server cap");

    for (method, is_required) in
        [("createChatSubscriptionInviteLink", true), ("createInvoiceLink", false)]
    {
        let entry = field(&ir, method, "subscription_period");
        assert_eq!(entry["required"], is_required);
        assert!(entry["type"]["default"].is_null(), "a permitted value is not a default");
        assert_eq!(entry["type"]["one_of"], json!([2592000]));
    }

    let price = &field(&ir, "createChatSubscriptionInviteLink", "subscription_price")["type"];
    assert_eq!((price["min"].as_i64(), price["max"].as_i64()), (Some(1), Some(10_000)));
    assert!(price["default"].is_null());

    for owner in ["InlineQueryResultLocation", "InputLocationMessageContent", "sendLocation"] {
        let entry = field(&ir, owner, "live_period");
        assert_eq!(entry["required"], false);
        assert_eq!(entry["type"]["kind"], "integer");
        assert!(entry["type"]["min"].is_null());
        assert!(entry["type"]["max"].is_null(), "the sentinel must bypass the finite range");
        let mut rules = vec![
            "IntegerRangeOrSpecial { min: 60, max: 86400, special: 2147483647, ephemeral_only: \
             None }",
        ];
        if owner == "sendLocation" {
            rules[0] = "IntegerRangeOrSpecial { min: 60, max: 86400, special: 2147483647, \
                        ephemeral_only: Some(0) }";
        }
        assert_eq!(entry["type"]["rules"], json!(rules), "{owner}");
    }

    assert_eq!(
        field(&ir, "SuggestedPostPrice", "amount")["type"]["rules"],
        json!([
            "IntegerRangeWhen { min: 5, max: 100000, condition: StringField { name: \"currency\", \
             value: \"XTR\" } }",
            "IntegerRangeWhen { min: 10000000, max: 10000000000000, condition: StringField { \
             name: \"currency\", value: \"TON\" } }",
        ])
    );
    assert_eq!(
        field(&ir, "createInvoiceLink", "subscription_period")["type"]["rules"],
        json!([
            "RequiresStringFieldValue { name: \"currency\", value: \"XTR\" }",
            "RequiresSiblingSumAtMost { name: \"prices\", item_field: \"amount\", max: 10000 }",
        ])
    );
}

#[test]
fn changing_documented_clauses_invalidates_current_golden() {
    let html = frozen();
    let golden = project(&html);
    for (before, after) in [
        ("always be 2592000", "always be 2592001"),
        ("in nanograms must be between 10000000", "in nanograms must be between 10000001"),
        ("be between 60 and 86400", "be between 61 and 86400"),
        ("Must be 0 for ephemeral messages", "Must be 1 for ephemeral messages"),
    ] {
        let changed = html.replace(before, after);
        assert_ne!(html, changed, "negative control must change source: {before}");
        let mut candidate = project(&changed);
        // Ignore changed prose and source provenance: require changed machine facts.
        let shapes = |data: &mut Value| {
            data.as_object_mut().unwrap().remove("source");
            for (group, fields) in [("methods", "args"), ("objects", "fields")] {
                for owner in data[group].as_array_mut().unwrap() {
                    if let Some(list) = owner[fields].as_array_mut() {
                        for f in list {
                            for key in ["description", "description_md", "links"] {
                                f.as_object_mut().unwrap().remove(key);
                            }
                        }
                    }
                }
            }
        };
        shapes(&mut candidate);
        let mut expected = golden.clone();
        shapes(&mut expected);
        assert!(!tba_dom_ir::diff_against_golden(&candidate, &expected).is_empty(), "{before}");
    }
}

#[test]
fn float_ranges_do_not_turn_fractional_fields_into_integer_fields() {
    let html = frozen();
    let ir = project(&html);
    for (owner, name, max) in [
        ("Location", "horizontal_accuracy", 1500),
        ("InputMediaLocation", "horizontal_accuracy", 1500),
        ("InlineQueryResultLocation", "horizontal_accuracy", 1500),
        ("InputLocationMessageContent", "horizontal_accuracy", 1500),
        ("sendLocation", "horizontal_accuracy", 1500),
        ("editMessageLiveLocation", "horizontal_accuracy", 1500),
        ("AreaPosition", "rotation_angle", 360),
        ("InputStoryContentVideo", "duration", 60),
    ] {
        let field = field(&ir, owner, name);
        assert_eq!(field["type"]["kind"], "float");
        assert_eq!(field["type"]["rules"], json!([format!("FloatRange {{ min: 0, max: {max} }}")]));
    }

    let changed = html.replace("in meters; 0-1500", "in meters; 0-1499");
    assert_ne!(changed, html);
    let changed = project(&changed);
    assert_eq!(
        field(&changed, "sendLocation", "horizontal_accuracy")["type"]["rules"],
        json!(["FloatRange { min: 0, max: 1499 }"])
    );
    assert_eq!(field(&ir, "sendLocation", "latitude")["type"]["rules"], json!([]));
}

#[test]
fn application_clamps_and_conditional_number_domains_keep_their_scope() {
    let ir = project(&frozen());
    for name in ["sendWidget", "InputWidgetMessageContent"] {
        let height = &field(&ir, name, "height")["type"];
        assert!(height["min"].is_null() && height["max"].is_null());
        assert_eq!(height["rules"], json!(["ClientClampRange { min: 50, max: 600 }"]));
    }
    let rules = &field(&ir, "Dice", "value")["type"]["rules"];
    assert_eq!(rules.as_array().unwrap().len(), 6);
    assert_eq!(rules[5], r#"IntegerRangeWhen { min: 1, max: 64, condition: StringField { name: "emoji", value: "🎰" } }"#);
    let star_rules = &field(&ir, "StarAmount", "nanostar_amount")["type"]["rules"];
    assert_eq!(*star_rules, json!([r#"SignedIntegerRange { min: -999999999, max: 999999999, negative_only_when: IntegerFieldAtMost { name: "amount", max: 0 } }"#]));
    let affiliate_rules = &field(&ir, "AffiliateInfo", "nanostar_amount")["type"]["rules"];
    assert_eq!(*affiliate_rules, json!(["SignedIntegerRange { min: -999999999, max: 999999999, negative_only_when: RefundTransaction }"]));
    let premium_rules = &field(&ir, "giftPremiumSubscription", "star_count")["type"]["rules"];
    assert_eq!(premium_rules.as_array().unwrap().len(), 3);
    assert_eq!(premium_rules[2], r#"IntegerEqualsWhen { value: 2500, condition: IntegerFieldEquals { name: "month_count", value: 12 } }"#);
}

#[test]
fn relative_dates_and_cross_field_rules_are_not_absolute_integer_limits() {
    let ir = project(&frozen());
    let close = &field(&ir, "sendPoll", "close_date")["type"];
    assert!(close["min"].is_null() && close["max"].is_null());
    assert_eq!(close["rules"], json!([
        "FutureUnixTimestamp { min_seconds_ahead: 5, max_seconds_ahead: 2628000 }",
        r#"RequiresAbsentField { name: "open_period" }"#,
    ]));
    assert_eq!(field(&ir, "sendPoll", "open_period")["type"]["rules"], json!([
        r#"RequiresAbsentField { name: "close_date" }"#,
    ]));
    assert_eq!(field(&ir, "SuggestedPostParameters", "send_date")["type"]["rules"], json!([
        "FutureUnixTimestamp { min_seconds_ahead: 300, max_seconds_ahead: 2678400 }",
    ]));
    for owner in ["sendMessageDraft", "sendRichMessageDraft"] {
        assert_eq!(field(&ir, owner, "draft_id")["type"]["rules"], json!(["NonZero"]));
    }
    assert_eq!(field(&ir, "setGameScore", "score")["type"]["rules"], json!(["NonNegative"]));
    assert_eq!(field(&ir, "InputChecklistTask", "id")["type"]["rules"], json!([
        r#"PositiveUniqueIn { collection: "checklist.tasks" }"#,
    ]));
}

#[test]
fn observed_editorial_changes_leave_contract_types_and_rules_in_place() {
    let html = frozen();
    let mut revised = html.clone();
    for (from, to) in [
        ("direction in which user is moving", "direction in which the user is moving"),
        ("sticker with total length", "sticker with a total length"),
        ("strictly increased order", "strictly increasing order"),
        ("price must no exceed", "price must not exceed"),
        ("between 300 second and", "between 300 seconds and"),
    ] {
        assert!(revised.contains(from), "{from}");
        revised = revised.replace(from, to);
    }
    let old = project(&html);
    let new = project(&revised);
    for (owner, name) in [
        ("Location", "heading"),
        ("setStickerKeywords", "keywords"),
        ("InputSticker", "keywords"),
        ("InputInvoiceMessageContent", "suggested_tip_amounts"),
        ("createInvoiceLink", "suggested_tip_amounts"),
        ("createInvoiceLink", "subscription_period"),
        ("SuggestedPostParameters", "send_date"),
    ] {
        assert_eq!(field(&old, owner, name)["type"], field(&new, owner, name)["type"]);
    }
}
