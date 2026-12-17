#![cfg(feature = "rich-text-projection")]

use telorite::{types::RichMessage, utils::rich_text_projection::project_rich_message};

#[test]
fn public_facade_projects_an_empty_message() {
    let wire = serde_json::json!({"blocks": []});
    let message: RichMessage = serde_json::from_value(wire).unwrap();
    let result = project_rich_message(&message);
    assert_eq!(result.text(), "");
    assert!(result.blocks().is_empty());
}
