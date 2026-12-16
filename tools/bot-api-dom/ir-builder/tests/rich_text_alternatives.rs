use serde_json::{json, Value};

fn frozen() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/bot-api-10.5/api.html.gz");
    let output = std::process::Command::new("gzip").arg("-dc").arg(path).output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

fn rich_text_elements(html: &str) -> Vec<Value> {
    let ir = tba_dom_ir::ir_from_html_unchecked(html).unwrap();
    ir["objects"].as_array().unwrap().iter().find(|obj| obj["name"] == "RichText").unwrap()
        ["elements"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn flat_and_recursive_rich_text_are_first_class_alternatives() {
    let html = frozen();
    let elements = rich_text_elements(&html);
    assert_eq!(elements.len(), 29);
    assert_eq!(elements[0]["kind"], "string");
    assert_eq!(elements[1], json!({"kind":"array","items":{"kind":"reference","name":"RichText"}}));
    assert!(elements[2..].iter().all(|obj| obj["kind"] == "reference"));

    let without_plain = html.replacen("String for plain text, an Array of", "an Array of", 1);
    assert_ne!(html, without_plain);
    assert_eq!(rich_text_elements(&without_plain), elements[1..]);
}
