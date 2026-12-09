#![cfg(feature = "cbor-serializer")]

use serde_cbor::{from_slice, to_vec, Value};
use teloxide::types::WebhookInfo;

fn no_webhook() -> WebhookInfo {
    WebhookInfo {
        url: None,
        has_custom_certificate: false,
        pending_update_count: 0,
        ip_address: None,
        last_error_date: None,
        last_error_message: None,
        last_synchronization_error_date: None,
        max_connections: None,
        allowed_updates: None,
    }
}

fn url_field(value: &Value) -> Option<&str> {
    match value {
        Value::Map(entries) => entries.iter().find_map(|(key, value)| match (key, value) {
            (Value::Text(name), Value::Text(url)) if name == "url" => Some(url.as_str()),
            _ => None,
        }),
        _ => None,
    }
}

#[test]
fn no_webhook_cbor_keeps_the_required_empty_url() {
    let info = no_webhook();
    let wire = to_vec(&info).unwrap();

    assert_eq!(url_field(&from_slice::<Value>(&wire).unwrap()), Some(""));
    assert_eq!(from_slice::<WebhookInfo>(&wire).unwrap(), info);
}

#[test]
fn nonempty_cbor_url_round_trips_unchanged() {
    let info =
        WebhookInfo { url: Some("https://example.com/hook".parse().unwrap()), ..no_webhook() };
    let wire = to_vec(&info).unwrap();

    assert_eq!(url_field(&from_slice::<Value>(&wire).unwrap()), Some("https://example.com/hook"));
    assert_eq!(from_slice::<WebhookInfo>(&wire).unwrap(), info);
}
