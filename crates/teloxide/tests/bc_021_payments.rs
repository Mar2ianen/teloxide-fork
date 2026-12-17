use serde::{de::DeserializeOwned, Serialize};
use telorite::types::{LabeledPrice, OrderInfo, PreCheckoutQuery, SuccessfulPayment};

fn check_formats<T>(value: &T)
where
    T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let json = serde_json::to_string(value).unwrap();
    let cbor = serde_cbor::to_vec(value).unwrap();
    assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value);
    assert_eq!(&serde_cbor::from_slice::<T>(&cbor).unwrap(), value);
}

#[test]
fn signed_components_round_trip_without_changing_old_positive_values() {
    for amount in [-500, 0, 145, i64::from(u32::MAX)] {
        check_formats(&LabeledPrice::new("component", amount));
    }
}

#[test]
fn both_payment_objects_distinguish_absent_empty_and_populated() {
    let payment = serde_json::json!({
        "currency": "USD", "total_amount": 145, "invoice_payload": "payload",
        "telegram_payment_charge_id": "telegram", "provider_payment_charge_id": "provider"
    });
    let pre_checkout = serde_json::json!({
        "id": "test", "from": {"id": 7, "is_bot": false, "first_name": "Ann"},
        "currency": "USD", "total_amount": 145, "invoice_payload": "payload"
    });
    for (wire, expected) in [
        (None, None),
        (Some(serde_json::Value::Null), None),
        (Some(serde_json::json!({})), Some(OrderInfo::default())),
        (
            Some(serde_json::json!({"name": "Ann"})),
            Some(OrderInfo { name: Some("Ann".into()), ..OrderInfo::default() }),
        ),
    ] {
        let payment_wire = |mut base: serde_json::Value| {
            if let Some(value) = &wire {
                base["order_info"] = value.clone();
            }
            base
        };
        let payment: SuccessfulPayment =
            serde_json::from_value(payment_wire(payment.clone())).unwrap();
        let pre_checkout: PreCheckoutQuery =
            serde_json::from_value(payment_wire(pre_checkout.clone())).unwrap();
        assert_eq!(payment.order_info, expected);
        assert_eq!(pre_checkout.order_info, expected);
        for json in
            [serde_json::to_value(&payment).unwrap(), serde_json::to_value(&pre_checkout).unwrap()]
        {
            assert_eq!(json.get("order_info").is_some(), expected.is_some());
        }
        check_formats(&payment);
        check_formats(&pre_checkout);
    }
}
