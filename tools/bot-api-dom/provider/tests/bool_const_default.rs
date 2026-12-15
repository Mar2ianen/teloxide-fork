//! Bool const/default separation fixtures (P1 of the tba-schema #8 /
//! teloxide #795 review): a `True` type cell is a literal constraint,
//! a prose "defaults to X" is a default — the provider must carry
//! them in separate slots and never reconstruct provenance by
//! re-parsing prose downstream.
//!
//! Expected values below are derived from the fixture HTML itself
//! (type cell + description), not from observed parser output.

use tba_parser::{get, ObjectData, Type};

fn doc_with_field(field_type: &str, field_desc: &str) -> String {
    format!(
        r##"<h3>Recent changes</h3>
<h4>November 22, 2026</h4>
<p><strong>Bot API 10.5</strong></p>
<h3>Getting updates</h3>
<h4><a href="#getme">getMe</a></h4>
<p>Returns information about the bot in form of a <a href="#botfullinfo">BotFullInfo</a> object.</p>
<h4><a href="#botfullinfo">BotFullInfo</a></h4><p>Basic bot information.</p>
<table><thead><tr><th>Field</th><th>Type</th><th>Description</th></tr></thead>
<tbody>
<tr><td>flag</td><td>{field_type}</td><td>{field_desc}</td></tr>
</tbody></table>"##
    )
}

fn flag_kind(html: &str) -> (Type, Vec<String>) {
    let parsed = get(html).expect("fixture must parse");
    let bot = &parsed.objects[0];
    let ObjectData::Fields(fields) = &bot.data else {
        panic!("BotFullInfo must have fields");
    };
    let flag = fields.iter().find(|f| f.name == "flag").expect("flag field");
    let kinds: Vec<String> = parsed
        .diagnostics
        .iter()
        .filter(|d| d.field == "flag")
        .map(|d| d.kind.to_string())
        .collect();
    (flag.kind.clone(), kinds)
}

#[test]
fn true_cell_is_const_not_default() {
    let (kind, diags) = flag_kind(&doc_with_field("True", "Optional. Always true when present."));
    assert_eq!(kind, Type::Bool { const_value: Some(true), default: None });
    assert!(diags.is_empty(), "unexpected diagnostics: {:?}", diags);
}

#[test]
fn boolean_with_prose_default_true_is_default_not_const() {
    let (kind, _) =
        flag_kind(&doc_with_field("Boolean", "Optional. A flag. Defaults to true."));
    assert_eq!(kind, Type::Bool { const_value: None, default: Some(true) });
}

#[test]
fn boolean_with_trailing_prose_default_false_is_default() {
    let (kind, _) =
        flag_kind(&doc_with_field("Boolean", "Optional. A flag, defaults to false."));
    assert_eq!(kind, Type::Bool { const_value: None, default: Some(false) });
}

#[test]
fn true_cell_with_agreeing_prose_default_keeps_const() {
    let (kind, diags) =
        flag_kind(&doc_with_field("True", "Optional. A flag. Defaults to true."));
    assert_eq!(kind, Type::Bool { const_value: Some(true), default: None });
    assert!(
        !diags.iter().any(|k| k == "conflicting-const"),
        "agreeing prose must not diagnose a conflict: {:?}", diags
    );
}

#[test]
fn true_cell_with_conflicting_prose_default_diagnoses_conflict() {
    let (kind, diags) =
        flag_kind(&doc_with_field("True", "Optional. A flag. Defaults to false."));
    assert_eq!(
        kind,
        Type::Bool { const_value: Some(true), default: None },
        "const must survive a conflicting prose default"
    );
    assert!(
        diags.iter().any(|k| k == "conflicting-const"),
        "conflict must be diagnosed, got: {:?}", diags
    );
}

#[test]
fn nested_bool_const_survives_array_and_or() {
    let (kind, _) = flag_kind(&doc_with_field("Array of True", "Optional. Flags."));
    assert_eq!(
        kind,
        Type::Array(Box::new(Type::Bool { const_value: Some(true), default: None }))
    );

    let (kind, _) = flag_kind(&doc_with_field("True or String", "Optional. Flag or text."));
    assert_eq!(
        kind,
        Type::Or(vec![
            Type::Bool { const_value: Some(true), default: None },
            Type::String {
                default: None,
                min_len: None,
                max_len: None,
                one_of: vec![],
                const_value: None,
            },
        ])
    );
}

#[test]
fn metamorphic_comment_split_inside_default_word_preserves_meaning() {
    let plain = doc_with_field("Boolean", "Optional. A flag. Defaults to true.");
    let split = doc_with_field("Boolean", "Optional. A flag. Defaults to tr<!--split-->ue.");
    let (kind_plain, _) = flag_kind(&plain);
    let (kind_split, _) = flag_kind(&split);
    assert_eq!(kind_plain, kind_split);
    assert_eq!(
        kind_plain,
        Type::Bool { const_value: None, default: Some(true) }
    );
}

#[test]
fn metamorphic_agreeing_prose_does_not_change_true_cell() {
    let bare = doc_with_field("True", "Optional. Always true when present.");
    let agreeing = doc_with_field("True", "Optional. Always true when present. Defaults to true.");
    let (kind_bare, _) = flag_kind(&bare);
    let (kind_agreeing, _) = flag_kind(&agreeing);
    assert_eq!(kind_bare, kind_agreeing);
}
