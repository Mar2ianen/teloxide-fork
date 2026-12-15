//! Bool const/default slot separation and unified Unicode length
//! coherence fixtures (shared vectors with tba-schema's
//! `string_len_definitely_outside`).

use serde_json::{json, Value};
use tba_dom_ir::{ir_from_html_unchecked, validate_ir};

fn doc_with_field(field_type: &str, field_desc: &str) -> String {
    format!(
        r##"<html><body>
<h3>Recent changes</h3>
<h4>November 22, 2026</h4>
<p><strong>Bot API 10.5</strong></p>
<h3>Getting updates</h3>
<h4><a class="anchor" name="getme" href="#getme">getMe</a></h4>
<p>Returns information about the bot in form of a <a href="#botfullinfo">BotFullInfo</a> object.</p>
<h4><a class="anchor" name="botfullinfo" href="#botfullinfo">BotFullInfo</a></h4>
<p>Full information about the bot.</p>
<table class="table"><thead><tr><th>Field</th><th>Type</th><th>Description</th></tr></thead>
<tbody>
<tr><td>flag</td><td>{field_type}</td><td>{field_desc}</td></tr>
</tbody></table>
</body></html>"##
    )
}

fn flag_type(html: &str) -> Value {
    let ir = ir_from_html_unchecked(html).expect("mini doc parses");
    let bot = ir["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["name"] == "BotFullInfo")
        .expect("BotFullInfo");
    bot["fields"].as_array().unwrap().iter().find(|f| f["name"] == "flag").expect("flag field")
        ["type"]
        .clone()
}

#[test]
fn true_cell_becomes_const_without_default() {
    let ty = flag_type(&doc_with_field("True", "Always True"));
    assert_eq!(ty["const"], Value::Bool(true));
    assert!(ty.get("default").is_none(), "const node must not carry default: {ty}");
}

#[test]
fn boolean_prose_default_becomes_default_without_const() {
    let ty = flag_type(&doc_with_field("Boolean", "Optional. A flag. Defaults to true."));
    assert_eq!(ty["default"], Value::Bool(true));
    assert!(ty.get("const").is_none(), "default node must not carry const: {ty}");
}

#[test]
fn true_cell_with_conflicting_prose_default_keeps_const() {
    // Provider diagnoses the conflict and keeps the const; the IR
    // must not silently turn this into default:false.
    let ty = flag_type(&doc_with_field("True", "Optional. A flag. Defaults to false."));
    assert_eq!(ty["const"], Value::Bool(true), "const must survive: {ty}");
    assert!(ty.get("default").is_none(), "conflicting default must be dropped: {ty}");
}

#[test]
fn true_cell_with_agreeing_prose_default_keeps_const() {
    let ty = flag_type(&doc_with_field("True", "Optional. A flag. Defaults to true."));
    assert_eq!(ty["const"], Value::Bool(true));
    assert!(ty.get("default").is_none(), "{ty}");
}

fn ir_with_string_type(ty: Value) -> Value {
    json!({
        "format": "tba-dom-ir/1",
        "objects": [{
            "name": "A", "kind": "fields",
            "fields": [{"name": "s", "required": true, "type": ty}],
            "elements": []
        }],
        "methods": []
    })
}

fn const_range_errors(ty: Value) -> Vec<String> {
    let (errors, _) = validate_ir(&ir_with_string_type(ty));
    errors.iter().map(|d| d.code.to_string()).collect()
}

#[test]
fn unicode_joint_gap_between_measures_is_out_of_range() {
    // U+1F600 measures 1 scalar / 2 UTF-16 units / 4 bytes; no unit
    // gives length 3, so min_len == max_len == 3 is definitely out.
    let codes = const_range_errors(json!({
        "kind": "string", "const": "\u{1f600}", "default": null,
        "min_len": 3, "max_len": 3, "one_of": []
    }));
    assert!(
        codes.iter().any(|c| c == "E_STRING_CONST_OUT_OF_RANGE"),
        "joint gap must be diagnosed: {codes:?}"
    );
}

#[test]
fn unicode_ambiguous_length_is_not_out_of_range() {
    // "éé": 2 scalars / 2 UTF-16 / 4 bytes against min_len 3 —
    // inside under bytes, outside under scalars: ambiguous, kept.
    let codes = const_range_errors(json!({
        "kind": "string", "const": "\u{e9}\u{e9}", "default": null,
        "min_len": 3, "max_len": null, "one_of": []
    }));
    assert!(
        !codes.iter().any(|c| c == "E_STRING_CONST_OUT_OF_RANGE"),
        "ambiguous length must not be diagnosed: {codes:?}"
    );
    // Definitely outside: 3 scalars above max_len 2 under every unit.
    let codes = const_range_errors(json!({
        "kind": "string", "const": "\u{e9}\u{e9}\u{e9}", "default": null,
        "min_len": null, "max_len": 2, "one_of": []
    }));
    assert!(
        codes.iter().any(|c| c == "E_STRING_CONST_OUT_OF_RANGE"),
        "definite overflow must be diagnosed: {codes:?}"
    );
}

#[test]
fn bool_const_false_alone_is_rejected_by_validator() {
    // Mirrors type_ir: only const:true has a lowering; const:false
    // must not round-trip build -> validate -> schema_from_ir.
    let (errors, _) = validate_ir(&ir_with_string_type(json!({
        "kind": "bool", "const": false
    })));
    let codes: Vec<&str> = errors.iter().map(|d| d.code).collect();
    assert!(codes.contains(&"E_BOOL_CONST_VALUE"), "codes: {codes:?}");
}

#[test]
fn negative_length_bounds_are_diagnosed_not_ignored() {
    let (errors, _) = validate_ir(&ir_with_string_type(json!({
        "kind": "string", "const": "a", "default": null,
        "min_len": -1, "max_len": null, "one_of": []
    })));
    let codes: Vec<&str> = errors.iter().map(|d| d.code).collect();
    assert!(codes.contains(&"E_RANGE_NEGATIVE"), "codes: {codes:?}");
}

#[test]
fn bool_node_with_both_const_and_default_is_rejected() {
    let (errors, _) = validate_ir(&ir_with_string_type(json!({
        "kind": "bool", "const": true, "default": false
    })));
    let codes: Vec<&str> = errors.iter().map(|d| d.code).collect();
    assert!(codes.contains(&"E_BOOL_AMBIGUOUS"), "codes: {codes:?}");
}
