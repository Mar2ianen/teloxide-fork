use serde_json::{json, Value};
use tba_dom_ir::ir_from_html_unchecked;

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
fn bool_default_is_not_a_literal() {
    for value in [true, false] {
        let doc = doc_with_field("Boolean", &format!("Optional. Defaults to {value}."));
        assert_eq!(flag_type(&doc), json!({"kind":"bool","default":value,"rules":[]}));
    }
}

#[test]
fn literal_and_default_are_mutually_exclusive_even_if_they_agree() {
    assert_eq!(
        flag_type(&doc_with_field("True", "Always True.")),
        json!({"kind":"bool","const":true,"rules":[]})
    );
    for value in [true, false] {
        let doc = doc_with_field("True", &format!("Always True. Defaults to {value}."));
        let error = ir_from_html_unchecked(&doc).unwrap_err();
        assert_eq!(error.code, "E_BOOL_AMBIGUOUS", "{error:?}");
    }
}

#[test]
fn nested_true_cell_is_literal_but_parent_prose_does_not_default_leaves() {
    let literal = flag_type(&doc_with_field("Array of True", "Optional. Returns flags."));
    assert_eq!(literal["items"], json!({"kind":"bool","const":true}));
    let plain = flag_type(&doc_with_field("Array of Boolean", "Optional. Defaults to true."));
    assert_eq!(plain["items"], json!({"kind":"bool"}));
}

#[test]
fn qualified_defaults_are_not_general_defaults() {
    for clause in [
        "Optional. Defaults to False for quizzes and to True for regular polls.",
        "Optional. Defaults to True for channels.",
        "Optional. Defaults to False for quizzes.",
        "Optional. Defaults to True for quizzes and to False for regular polls.",
    ] {
        assert_eq!(
            flag_type(&doc_with_field("Boolean", clause)),
            json!({"kind":"bool","rules":[]})
        );
    }
}

#[test]
fn universal_defaults_allow_unrelated_prose_before_or_after() {
    for clause in [
        "Optional. Pass True if needed, defaults to False",
        "Optional. Defaults to False, in which case the keyboard can be hidden.",
        "Optional. Defaults to False. For quizzes, the toolbar looks different.",
    ] {
        assert_eq!(
            flag_type(&doc_with_field("Boolean", clause)),
            json!({"kind":"bool","default":false,"rules":[]})
        );
    }
}

#[test]
fn ir_boolean_defaults_must_be_boolean() {
    let doc = doc_with_field("Boolean", "Optional. Returns a flag.");
    let mut ir = ir_from_html_unchecked(&doc).unwrap();
    let idx =
        ir["objects"].as_array().unwrap().iter().position(|o| o["name"] == "BotFullInfo").unwrap();
    for default in [json!("false"), json!(0), json!([]), json!(false), json!(true), Value::Null] {
        let acceptable = default.is_boolean() || default.is_null();
        ir["objects"][idx]["fields"][0]["type"]["default"] = default;
        let (errors, _) = tba_dom_ir::validate_ir(&ir);
        assert_eq!(
            errors.iter().any(|e| e.code == "E_BOOL_DEFAULT_VALUE"),
            !acceptable,
            "{errors:?}"
        );
    }
}
