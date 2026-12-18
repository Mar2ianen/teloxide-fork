use super::{classify_message_route, MessageMediaKind, MessageWireRoute};

#[test]
fn wire_route_selects_without_reading_recursive_payloads() {
    use serde_json::json;
    use MessageWireRoute::{Media, Service, Unspecified};

    for (wire, expected) in [
        (json!({}), Unspecified),
        (json!({"future_content": {}, "caption": "retained"}), Unspecified),
        (
            json!({"text": "parent", "reply_to_message": {"text": "child"}}),
            Media(MessageMediaKind::Text),
        ),
        (json!({"pinned_message": {"text": "pinned"}}), Service("pinned_message")),
        (
            json!({"checklist_tasks_done": {"checklist_message": {"text": "original"}}}),
            Service("checklist_tasks_done"),
        ),
        (
            json!({"poll_option_added": {"poll_message": {"text": "original"}}}),
            Service("poll_option_added"),
        ),
    ] {
        assert_eq!(classify_message_route(&wire), Ok(expected), "{wire}");
    }

    for (wire, expected) in [
        (
            json!({"text": "a", "pinned_message": {}}),
            "message content has conflicting service or media discriminators",
        ),
        (
            json!({"caption": "orphan"}),
            "message content has a known media field without its owning discriminator",
        ),
        (
            json!({"text": "a", "caption": "not owned"}),
            "known message field is not owned by the selected content variant",
        ),
    ] {
        assert_eq!(classify_message_route(&wire), Err(expected), "{wire}");
    }
}
