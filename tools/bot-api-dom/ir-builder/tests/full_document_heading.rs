use serde_json::Value;
use tba_dom_ir::{ir_from_html_unchecked, sha256_hex, PINNED_HTML_SHA256};

#[test]
#[ignore = "requires the checked-in Bot API snapshot, decompressed"]
fn padded_headings_keep_full_snapshot_ir() {
    let path = std::env::var("TBA_DOM_TEST_HTML").expect("path to the pinned HTML");
    let source = std::fs::read_to_string(path).unwrap();
    assert_eq!(sha256_hex(source.as_bytes()), PINNED_HTML_SHA256);
    let mut baseline = ir_from_html_unchecked(&source).unwrap();
    assert_eq!(baseline["objects"].as_array().unwrap().len(), 426);
    assert_eq!(baseline["methods"].as_array().unwrap().len(), 194);
    baseline["source"]["html_sha256"] = Value::Null;
    let marker = "<h4><a";
    let count = source.matches(marker).count();
    assert_eq!(count, 636);
    for outer in ["\n  ", "&#160;", "<span> </span>"] {
        let input = source.replace(marker, &format!("<h4>{outer}<a"));
        let mut actual = ir_from_html_unchecked(&input).unwrap();
        actual["source"]["html_sha256"] = Value::Null;
        assert!(actual == baseline, "IR differs for markup {outer:?}");
    }
}
