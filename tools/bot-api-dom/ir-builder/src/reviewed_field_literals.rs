//! Field-scoped corrections for reviewed Bot API prose shapes.
use serde_json::{json, Value};

fn quoted(text: &str) -> Vec<&str> {
    text.split('“').skip(1).filter_map(|s| s.split_once('”').map(|(value, _)| value)).collect()
}

pub(crate) fn apply(owner: &str, name: &str, description: &str, field: &mut Value) {
    let ty = &mut field["type"];
    match (owner, name) {
        ("createNewStickerSet", "sticker_type") => {
            if let Some((choices, default)) = description
                .strip_prefix("Type of stickers in the set, pass ")
                .and_then(|s| s.split_once(". By default, a "))
                .and_then(|(choices, default)| {
                    Some((quoted(choices), default.strip_suffix(" sticker set is created.")?))
                })
            {
                if choices.contains(&default) {
                    ty["one_of"] = json!(choices);
                    ty["default"] = json!(default);
                }
            }
        }
        ("sendPoll", "type") => {
            if let Some((choices, default)) =
                description.strip_prefix("Poll type, ").and_then(|s| s.split_once(", defaults to "))
            {
                let choices = quoted(choices);
                if let [value] = quoted(default).as_slice() {
                    if choices.contains(value) {
                        ty["default"] = json!(value);
                    }
                }
            }
        }
        ("InaccessibleMessage", "date") => {
            if let Some(value) = description
                .strip_prefix("Always ")
                .and_then(|s| {
                    s.strip_suffix(
                        ". The field can be used to differentiate regular and inaccessible \
                         messages.",
                    )
                })
                .and_then(|s| s.parse::<i64>().ok())
            {
                ty["one_of"] = json!([value]);
            }
        }
        ("RichBlockListItem" | "InputRichBlockListItem", "type") => {
            if let Some(list) = description.strip_prefix(
                "Optional. For ordered lists, the type of the item label; must be one of ",
            ) {
                let values = quoted(list);
                if !values.is_empty() {
                    ty["one_of"] = json!(values);
                }
            }
        }
        _ => {}
    }
}
