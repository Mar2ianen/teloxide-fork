use serde_json::{json, Value};
use teloxide_core::types::{Message, OrderInfo, Update, UpdateKind};

fn with_order_info(mut payload: Value, value: Option<&Value>) -> Value {
    if let Some(value) = value {
        payload.as_object_mut().unwrap().insert("order_info".into(), value.clone());
    }
    payload
}

fn assert_typed(info: Option<&OrderInfo>, expected: Option<&Value>) {
    assert_eq!(info.map(|value| serde_json::to_value(value).unwrap()).as_ref(), expected);
}

// The direct type fixtures cover the public Option fields. Exercise the
// actual containing messages and update envelopes too, including a typed
// assertion before serialization so an opaque fallback cannot pass.
#[test]
fn order_info_presence_in_message_and_update_paths() {
    let pre_checkout = json!({
        "id": "test-checkout",
        "from": {"id": 7, "is_bot": false, "first_name": "Ann"},
        "currency": "USD",
        "total_amount": 145,
        "invoice_payload": "test"
    });
    let payment = json!({
        "currency": "USD",
        "total_amount": 145,
        "invoice_payload": "test",
        "telegram_payment_charge_id": "test-telegram",
        "provider_payment_charge_id": "test-provider"
    });
    let cases = [None, Some(json!({})), Some(json!({"name":"Ann","email":"a@example.com"}))];

    for expected in &cases {
        let expected = expected.as_ref();
        let checkout = json!({
            "update_id": 1,
            "pre_checkout_query": with_order_info(pre_checkout.clone(), expected)
        });
        let checkout: Update = serde_json::from_str(&checkout.to_string()).unwrap();
        let UpdateKind::PreCheckoutQuery(query) = &checkout.kind else {
            panic!("expected typed pre-checkout query");
        };
        assert_typed(query.order_info.as_ref(), expected);
        let wire = serde_json::to_value(&checkout).unwrap();
        assert_eq!(wire["pre_checkout_query"].get("order_info"), expected);

        let message = json!({
            "message_id": 2,
            "date": 1700000000,
            "chat": {"id": 7, "type": "private", "first_name": "Ann"},
            "successful_payment": with_order_info(payment.clone(), expected)
        });
        let typed_message: Message = serde_json::from_str(&message.to_string()).unwrap();
        assert_typed(typed_message.successful_payment().unwrap().order_info.as_ref(), expected);
        let wire = serde_json::to_value(&typed_message).unwrap();
        assert_eq!(wire["successful_payment"].get("order_info"), expected);

        let update = json!({"update_id": 3, "message": message});
        let update: Update = serde_json::from_str(&update.to_string()).unwrap();
        let UpdateKind::Message(typed_message) = &update.kind else {
            panic!("expected typed payment message");
        };
        assert_typed(typed_message.successful_payment().unwrap().order_info.as_ref(), expected);
        let wire = serde_json::to_value(&update).unwrap();
        assert_eq!(wire["message"]["successful_payment"].get("order_info"), expected);
    }
}
