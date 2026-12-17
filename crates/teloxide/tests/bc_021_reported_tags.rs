use serde_cbor::Value;
use telorite::types::{AllowedUpdate, WebhookInfo};

#[test]
fn cbor_webhook_report_retains_unknown_without_outgoing_conversion() {
    assert_eq!(
        serde_cbor::to_vec(&AllowedUpdate::Message).unwrap(),
        serde_cbor::to_vec(&Value::Text("message".into())).unwrap()
    );
    let fixture = serde_json::json!({
        "url": "", "has_custom_certificate": false, "pending_update_count": 0,
        "allowed_updates": ["message", "future_update"]
    });
    let wire = serde_cbor::value::to_value(fixture).unwrap();
    let raw = serde_cbor::to_vec(&wire).unwrap();
    let info: WebhookInfo = serde_cbor::from_slice(&raw).unwrap();
    let tags = info.allowed_updates.as_ref().unwrap();
    assert_eq!(tags[0].known(), Some(AllowedUpdate::Message));
    assert_eq!(tags[1].as_str(), "future_update");
    assert_eq!(tags[1].known(), None);
    assert_eq!(serde_cbor::value::to_value(info).unwrap(), wire);
}
