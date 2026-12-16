use serde_json::json;
use teloxide_core::types::InlineQueryResult;

#[test]
fn remote_inline_document_builders_update_wire_metadata() {
    let source = json!({
        "type": "document", "id": "doc", "title": "Notes",
        "document_url": "https://example.com/notes.pdf", "mime_type": "application/pdf"
    });
    let InlineQueryResult::Document(doc) = serde_json::from_value(source.clone()).unwrap() else {
        panic!("remote document decoded into the wrong inline result variant");
    };
    let doc = doc
        .document_url("https://example.com/notes.zip".parse().unwrap())
        .mime_type("application/zip".parse().unwrap())
        .thumbnail_url("https://example.com/preview.jpg".parse().unwrap())
        .thumbnail_width(320)
        .thumbnail_height(180);
    let mut expected = source;
    expected["document_url"] = json!("https://example.com/notes.zip");
    expected["mime_type"] = json!("application/zip");
    expected["thumbnail_url"] = json!("https://example.com/preview.jpg");
    expected["thumbnail_width"] = json!(320);
    expected["thumbnail_height"] = json!(180);
    assert_eq!(serde_json::to_value(InlineQueryResult::Document(doc)).unwrap(), expected);
}
