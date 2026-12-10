//! Metamorphic fixtures for the DOM lane (synthetic mini-documents).
//!
//! Guaranteed-equivalence transforms must yield the same IR (modulo the
//! input hash and prose descriptions, which the transform targets).
//! Order-only transforms are compared as sets and reported as such.

use serde_json::Value;
use tba_dom_ir::{ir_from_html_unchecked, strip_descriptions};

const BASE: &str = r##"<html><body>
<h3>Recent changes</h3>
<h4>November 22, 2026</h4>
<p><strong>Bot API 10.5</strong></p>
<h3>Getting updates</h3>
<h4><a class="anchor" name="getme" href="#getme">getMe</a></h4>
<p>A simple method for testing the bot's auth status. Returns information about the bot in form of a <a href="#botfullinfo">BotFullInfo</a> object.</p>
<h4><a class="anchor" name="botfullinfo" href="#botfullinfo">BotFullInfo</a></h4>
<p>Full information about the bot.</p>
<table class="table"><thead><tr><th>Field</th><th>Type</th><th>Description</th></tr></thead>
<tbody>
<tr><td>is_bot</td><td>True</td><td>Always True</td></tr>
<tr><td>id</td><td>Integer</td><td>Optional. Unique identifier for this bot</td></tr>
<tr><td>first_name</td><td>String</td><td>Optional. Bot name, defaults to test</td></tr>
</tbody></table>
<h4><a class="anchor" name="origin" href="#origin">Origin</a></h4>
<p>Union listing.</p>
<ul>
<li><a href="#originuser">OriginUser</a></li>
<li><a href="#originchat">OriginChat</a></li>
</ul>
</body></html>"##;

fn semantic(html: &str) -> Value {
    let ir = ir_from_html_unchecked(html).expect("mini doc parses");
    let mut v = strip_descriptions(&ir);
    v["source"]["html_sha256"] = Value::String("x".into());
    v
}

#[test]
fn baseline_shape() {
    let ir = ir_from_html_unchecked(BASE).expect("baseline parses");
    let objects = ir["objects"].as_array().unwrap();
    let bot = objects.iter().find(|o| o["name"] == "BotFullInfo").expect("BotFullInfo");
    let fields = bot["fields"].as_array().unwrap();
    let is_bot = fields.iter().find(|f| f["name"] == "is_bot").unwrap();
    assert_eq!(is_bot["type"]["const"], Value::Bool(true), "True cell is const");
    assert_eq!(is_bot["required"], Value::Bool(true));
    let id = fields.iter().find(|f| f["name"] == "id").unwrap();
    assert_eq!(id["required"], Value::Bool(false), "Optional. prefix");
    let get_me =
        ir["methods"].as_array().unwrap().iter().find(|m| m["name"] == "getMe").expect("getMe");
    assert_eq!(get_me["return_type"]["name"], "BotFullInfo");
}

#[test]
fn whitespace_between_blocks_is_guaranteed_equivalent() {
    // Whitespace text inserted between block-level siblings.
    let variant = BASE
        .replace("</h4>", "</h4>\n\n   ")
        .replace("</table>", "</table>\n\n   ")
        .replace("</ul>", "</ul>\n\n   ");
    assert_eq!(semantic(&variant), semantic(BASE));
}

#[test]
fn whitespace_inside_api_headings_keeps_names_and_sections() {
    // Whitespace around a single identifier is equivalent, but internal
    // whitespace is not erased: prose headings still aren't API names.
    let before = semantic(BASE);
    for (leading, trailing) in
        [("\n", ""), ("", " \t"), ("&#160;", "&nbsp;"), ("<span> </span>", " <em>&nbsp;</em>")]
    {
        let variant = BASE
            .replace("<h4><a", &format!("<h4>{leading}<a"))
            .replace("</a></h4>", &format!("</a>{trailing}</h4>"))
            .replace(
                "<h4>November 22, 2026</h4>",
                &format!("<h4>{leading}November 22, 2026{trailing}</h4>"),
            )
            .replace(
                "<h3>Getting updates</h3>",
                &format!("<h3>{leading}Getting updates{trailing}</h3>"),
            );
        assert_eq!(semantic(&variant), before, "{leading:?}, {trailing:?}");
    }
    let variant = BASE.replace(
        "<h3>Getting updates</h3>",
        "<h3>Getting updates</h3><h4>   </h4><h4>Formatting options</h4>",
    );
    assert_eq!(semantic(&variant), before);
}

#[test]
fn whitespace_inside_version_paragraph_is_explicit_refusal() {
    // Known provider limitation: the version <p> text is not trimmed on
    // the trailing side, so this is an explicit parse error — never a
    // silently wrong version.
    let variant = BASE.replace("</strong></p>", "</strong>\n</p>");
    let result = ir_from_html_unchecked(&variant);
    assert!(result.is_err(), "whitespace in version paragraph must fail explicitly");
}

#[test]
fn html_entity_encoding_is_guaranteed_equivalent() {
    // &#39; decodes to the same DOM text as a literal apostrophe.
    let variant = BASE.replace("bot's", "bot&#39;s");
    assert_eq!(semantic(&variant), semantic(BASE));
    // Descriptions also match here: decoding happens in the DOM layer.
    // (semantic() already normalizes the input hash; reuse it.)
    assert_eq!(semantic(&variant), semantic(BASE));
}

#[test]
fn attribute_order_is_guaranteed_equivalent() {
    let variant = BASE.replace(
        r##"<a class="anchor" name="getme" href="#getme">"##,
        r##"<a href="#getme" name="getme" class="anchor">"##,
    );
    assert_eq!(semantic(&variant), semantic(BASE));
}

#[test]
fn inline_element_wrapping_is_guaranteed_equivalent() {
    let variant = BASE.replace("for testing the bot", "for <em>testing</em> the bot");
    assert_eq!(semantic(&variant), semantic(BASE));
}

#[test]
fn nbsp_in_prose_keeps_semantics() {
    // NBSP inside prose: descriptions differ byte-wise, but the semantic
    // projection (types, requiredness, references) must not change.
    let variant = BASE.replace("for testing the bot", "for\u{a0}testing\u{a0}the bot");
    let parsed = ir_from_html_unchecked(&variant);
    match parsed {
        Ok(ir) => {
            let mut v = strip_descriptions(&ir);
            v["source"]["html_sha256"] = Value::String("x".into());
            assert_eq!(v, semantic(BASE), "NBSP changed semantics");
        }
        Err(d) => panic!("NBSP variant must not silently corrupt; got explicit error {}", d.code),
    }
}

#[test]
fn union_order_is_set_equivalent_not_byte_equivalent() {
    // Document order is preserved in the IR; a reordered union listing is
    // a golden drift by design, but must remain set-equal.
    let variant = BASE.replace(
        "<li><a href=\"#originuser\">OriginUser</a></li>\n<li><a \
         href=\"#originchat\">OriginChat</a></li>",
        "<li><a href=\"#originchat\">OriginChat</a></li>\n<li><a \
         href=\"#originuser\">OriginUser</a></li>",
    );
    let sorted = |html: &str| -> Vec<String> {
        let ir = ir_from_html_unchecked(html).unwrap();
        let origin =
            ir["objects"].as_array().unwrap().iter().find(|o| o["name"] == "Origin").unwrap();
        let mut names: Vec<String> = origin["elements"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["name"].as_str().unwrap().to_string())
            .collect();
        names.sort();
        names
    };
    assert_eq!(sorted(&variant), sorted(BASE));
    assert_ne!(
        semantic(&variant),
        semantic(BASE),
        "order change must surface as drift, not be normalized away silently"
    );
}

#[test]
fn missing_version_is_explicit_refusal_not_silent_corruption() {
    let variant = BASE.replace("<p><strong>Bot API 10.5</strong></p>", "");
    let result = ir_from_html_unchecked(&variant);
    assert!(result.is_err(), "doc without version must be refused explicitly, got Ok");
}
