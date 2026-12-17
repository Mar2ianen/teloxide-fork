//! Same public tagged wire round trip on native and Workerd.

use super::fixture_types;
pub(super) fn rich_inline_round_trip() -> bool {
    let source = serde_json::json!({
        "blocks": [
            {"type": "paragraph", "text": ["Workerd fixture ", {
                "type": "url", "url": "https://example.com/",
                "text": {"type": "marked", "text": "link"}
            }]},
            {"type": "heading", "text": "Checked size", "size": 2},
            {"type": "buttons", "align": "left", "buttons": [{
                "text": {"type": "date_time", "text": "time", "unix_time": 1,
                    "date_time_format": "t"},
                "callback_data": "fixture"
            }]},
            {"type": "blockquote", "blocks": [
                {"type": "paragraph", "text": [{"type": "bold", "text": "Quoted"}]}
            ]},
            {"type": "details", "summary": "Details", "is_open": false, "blocks": [
                {"type": "expandable_blockquote", "blocks": [
                    {"type": "pullquote", "text": {"type": "italic", "text": "Example"}}
                ]}
            ]},
            {"type": "collage", "blocks": [
                {"type": "photo", "photo": {"media": "fixture-gallery-file"},
                    "caption": {"text": "Photo", "credit": null}},
                {"type": "paragraph", "text": "Second"}
            ], "caption": {"text": "Caption", "credit": {"type": "italic", "text": "Credit"}}},
            {"type": "list", "items": [{
                "type": "square", "value": -2, "has_checkbox": true, "is_checked": false,
                "blocks": [{"type": "table", "cells": [[{
                    "text": {"type": "bold", "text": "Header"}, "is_header": true,
                    "colspan": 2, "rowspan": null, "align": "left", "valign": "top"
                }]], "is_bordered": true, "is_striped": false, "is_compact": null,
                "caption": "Table"}]
            }]}
        ],
        "media": [{"id": "cover", "media": {"type": "photo", "media": "fixture-file-id"}}]
    });
    let wire = serde_json::json!({
        "id": "workerd-rich",
        "title": "Rich inline fixture",
        "input_message_content": {"rich_message": source},
        "type": "article"
    });
    let Ok(article) =
        serde_json::from_slice::<fixture_types::InlineQueryResult>(wire.to_string().as_bytes())
    else {
        return false;
    };
    let Ok(encoded) = serde_json::to_value(&article) else { return false };
    encoded == wire
}
