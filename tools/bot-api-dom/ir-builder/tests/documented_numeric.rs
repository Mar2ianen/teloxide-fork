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
        json!(["RequiresStringFieldValue { name: \"currency\", value: \"XTR\" }",])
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
