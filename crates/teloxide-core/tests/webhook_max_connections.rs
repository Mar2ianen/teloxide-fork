use teloxide_core::payloads::{setters::*, SetWebhook};

fn serialized_max_connections(value: Option<u32>) -> Option<u64> {
    let payload = SetWebhook::new("https://example.invalid/hook".parse().unwrap());
    let payload = match value {
        Some(value) => payload.max_connections(value),
        None => payload,
    };
    let json = serde_json::to_value(payload).unwrap();
    json.get("max_connections").map(|v| v.as_u64().unwrap())
}

#[test]
fn set_webhook_max_connections_covers_local_mode_domain() {
    // Omitted by default (server default applies); no client-side clamping
    // or mode inference — values are serialized exactly as given, from the
    // cloud range through the local Bot API maximum.
    assert_eq!(serialized_max_connections(None), None);
    for value in [1_u32, 40, 100, 101, 255, 256, 100_000] {
        assert_eq!(serialized_max_connections(Some(value)), Some(u64::from(value)), "{value}");
    }
}
