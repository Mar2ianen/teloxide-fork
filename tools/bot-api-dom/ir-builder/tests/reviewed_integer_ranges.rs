use serde_json::Value;
use tba_dom_ir::{ir_from_html_unchecked, sha256_hex, PINNED_HTML_SHA256};

fn method_type(ir: &Value, method: &str, param: &str) -> Value {
    let owner = ir["methods"].as_array().unwrap().iter().find(|m| m["name"] == method).unwrap();
    owner["args"].as_array().unwrap().iter().find(|p| p["name"] == param).unwrap()["type"].clone()
}

fn miniature(method: &str, clause: &str, kind: &str) -> String {
    format!(
        r##"<html><body>
<h3>Recent changes</h3>
<h4>November 22, 2026</h4>
<p><strong>Bot API 10.5</strong></p>
<h3>Getting updates</h3>
<h4><a class="anchor" name="testmethod" href="#testmethod">{method}</a></h4>
<p>Returns True on success.</p>
<table class="table"><thead><tr><th>Parameter</th><th>Type</th><th>Required</th><th>Description</th></tr></thead>
<tbody><tr><td>star_count</td><td>{kind}</td><td>Yes</td><td>{clause}</td></tr></tbody></table>
</body></html>"##
    )
}

#[test]
fn changing_html_bounds_changes_ir_and_no_other_method_inherits_them() {
    let phrase = |range| {
        format!(
            "The number of Telegram Stars that must be paid to buy access to the media; {range}"
        )
    };
    for (text, lo, hi) in [("1-25000", 1, 25_000), ("3-24999", 3, 24_999)] {
        let ir =
            ir_from_html_unchecked(&miniature("sendPaidMedia", &phrase(text), "Integer")).unwrap();
        let ty = method_type(&ir, "sendPaidMedia", "star_count");
        assert_eq!((ty["min"].as_i64(), ty["max"].as_i64()), (Some(lo), Some(hi)));
        assert!(ty["default"].is_null());
    }
    let ir =
        ir_from_html_unchecked(&miniature("anotherMethod", &phrase("3-24999"), "Integer")).unwrap();
    let ty = method_type(&ir, "anotherMethod", "star_count");
    assert!(ty["min"].is_null() && ty["max"].is_null());
}

#[test]
fn rejects_partial_reversed_and_contextual_clauses_in_reviewed_rows() {
    for clause in [
        "The number of Telegram Stars that must be paid to buy access to the media; 25000-1",
        "The number of Telegram Stars that must be paid to buy access to the media; 1-25000 for \
         local servers",
        "The number of Telegram Stars that must be paid to buy access to the media; 1.5-25000",
        "The number of Telegram Stars that must be paid to buy access to the media; \
         1-9223372036854775808",
    ] {
        let err =
            ir_from_html_unchecked(&miniature("sendPaidMedia", clause, "Integer")).unwrap_err();
        assert_eq!(err.code, "E_REVIEWED_INTEGER_RANGE", "{clause}");
        assert_eq!(err.path, "/methods/sendPaidMedia/star_count/type");
    }
    let clause =
        "The number of Telegram Stars that must be paid to buy access to the media; 1-25000";
    assert_eq!(
        ir_from_html_unchecked(&miniature("sendPaidMedia", clause, "String")).unwrap_err().code,
        "E_REVIEWED_INTEGER_RANGE"
    );
}

#[test]
#[ignore = "requires the checked-in Bot API snapshot, decompressed"]
fn frozen_snapshot_carries_all_ten_reviewed_scalar_ranges() {
    let html = std::fs::read_to_string(std::env::var("TBA_DOM_TEST_HTML").unwrap()).unwrap();
    assert_eq!(sha256_hex(html.as_bytes()), PINNED_HTML_SHA256);
    let ir = ir_from_html_unchecked(&html).unwrap();
    for (method, arg, min, max) in [
        ("getBusinessAccountGifts", "limit", 1, 100),
        ("getUserGifts", "limit", 1, 100),
        ("getChatGifts", "limit", 1, 100),
        ("getUserPersonalChatMessages", "limit", 1, 20),
        ("createChatInviteLink", "member_limit", 1, 99_999),
        ("editChatInviteLink", "member_limit", 1, 99_999),
        ("sendPaidMedia", "star_count", 1, 25_000),
        ("transferBusinessAccountStars", "star_count", 1, 10_000),
        ("sendPoll", "open_period", 5, 2_628_000),
        ("editSharedWidgetData", "cache_time", 5, 3_600),
    ] {
        let ty = method_type(&ir, method, arg);
        assert_eq!(
            (ty["min"].as_i64(), ty["max"].as_i64()),
            (Some(min), Some(max)),
            "{method}.{arg}"
        );
    }
    let html_mutant = html.replace("; 1-25000", "; 2-24999");
    assert_ne!(html_mutant, html, "HTML negative control must change the source");
    let mutant = ir_from_html_unchecked(&html_mutant).unwrap();
    let ty = method_type(&mutant, "sendPaidMedia", "star_count");
    assert_eq!((ty["min"].as_i64(), ty["max"].as_i64()), (Some(2), Some(24_999)));
}

fn object_type(ir: &Value, object: &str, field: &str) -> Value {
    let owner = ir["objects"].as_array().unwrap().iter().find(|o| o["name"] == object).unwrap();
    owner["fields"].as_array().unwrap().iter().find(|f| f["name"] == field).unwrap()["type"].clone()
}

#[test]
#[ignore = "requires the checked-in Bot API snapshot, decompressed"]
fn frozen_object_bounds_and_live_location_method_limits_are_extracted() {
    let html = std::fs::read_to_string(std::env::var("TBA_DOM_TEST_HTML").unwrap()).unwrap();
    assert_eq!(sha256_hex(html.as_bytes()), PINNED_HTML_SHA256);
    let ir = ir_from_html_unchecked(&html).unwrap();
    for (object, field, min, max) in [
        ("Location", "heading", 1, 360),
        ("BackgroundFillGradient", "rotation_angle", 0, 359),
        ("BackgroundTypeFill", "dark_theme_dimming", 0, 100),
        ("BackgroundTypeWallpaper", "dark_theme_dimming", 0, 100),
        ("BackgroundTypePattern", "intensity", 0, 100),
        ("KeyboardButtonRequestUsers", "max_quantity", 1, 10),
        ("ChatInviteLink", "member_limit", 1, 99_999),
        ("Birthdate", "day", 1, 31),
        ("Birthdate", "month", 1, 12),
        ("RichBlockSectionHeading", "size", 1, 6),
        ("InputRichBlockSectionHeading", "size", 1, 6),
        ("InputRichBlockMap", "zoom", 0, 24),
        ("InputRichBlockMap", "width", 0, 10_000),
        ("InputRichBlockMap", "height", 0, 10_000),
        ("InlineQueryResultLocation", "heading", 1, 360),
        ("InlineQueryResultLocation", "proximity_alert_radius", 1, 100_000),
        ("InputLocationMessageContent", "heading", 1, 360),
        ("InputLocationMessageContent", "proximity_alert_radius", 1, 100_000),
        ("StarTransaction", "nanostar_amount", 0, 999_999_999),
        ("BusinessOpeningHoursInterval", "opening_minute", 0, 10_080),
        ("BusinessOpeningHoursInterval", "closing_minute", 0, 11_520),
    ] {
        let ty = object_type(&ir, object, field);
        assert_eq!(
            (ty["min"].as_i64(), ty["max"].as_i64()),
            (Some(min), Some(max)),
            "{object}.{field}"
        );
    }
    for method in ["sendLocation", "editMessageLiveLocation"] {
        for (field, max) in [("heading", 360), ("proximity_alert_radius", 100_000)] {
            let ty = method_type(&ir, method, field);
            assert_eq!(
                (ty["min"].as_i64(), ty["max"].as_i64()),
                (Some(1), Some(max)),
                "{method}.{field}"
            );
        }
    }

    // Changing an object-clause value, a reviewed "between" limit and
    // an arithmetic factor in the original HTML changes the IR.
    let changed = html
        .replace("Day of the user&#39;s birth; 1-31", "Day of the user&#39;s birth; 1-30")
        .replace(
            "Must be between 1 and 360 if specified.",
            "Must be between 1 and 359 if specified.",
        )
        .replace("0 - 8 * 24 * 60", "0 - 9 * 24 * 60");
    let changed_ir = ir_from_html_unchecked(&changed).unwrap();
    assert_eq!(object_type(&changed_ir, "Birthdate", "day")["max"], 30);
    assert_eq!(method_type(&changed_ir, "sendLocation", "heading")["max"], 359);
    assert_eq!(object_type(&changed_ir, "InputLocationMessageContent", "heading")["max"], 359);
    assert_eq!(
        object_type(&changed_ir, "BusinessOpeningHoursInterval", "closing_minute")["max"],
        12_960
    );

    let invalid = html.replace("0 - 8 * 24 * 60", "0 - 8 * 24 * 60 * 2");
    let err = ir_from_html_unchecked(&invalid).unwrap_err();
    assert_eq!(err.code, "E_REVIEWED_INTEGER_RANGE");
    assert_eq!(err.path, "/objects/BusinessOpeningHoursInterval/closing_minute/type");
}
