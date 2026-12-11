#![cfg(feature = "cbor-serializer")]

use serde_cbor::Value;
use teloxide::types::SuggestedPostPaid;

fn ton(amount: Option<i64>) -> SuggestedPostPaid {
    SuggestedPostPaid {
        suggested_post_message: None,
        currency: "TON".to_owned(),
        amount,
        star_amount: None,
    }
}

fn expected_wire(amount: Option<i64>) -> Value {
    let mut fields = std::collections::BTreeMap::new();
    fields.insert(Value::Text("currency".to_owned()), Value::Text("TON".to_owned()));
    if let Some(amount) = amount {
        fields.insert(Value::Text("amount".to_owned()), Value::Integer(i128::from(amount)));
    }
    Value::Map(fields)
}

#[test]
fn cbor_preserves_omission_zero_and_wide_amounts() {
    for amount in [None, Some(0), Some(i64::from(u32::MAX) + 1), Some(10_000_000_000_000)] {
        let expected = ton(amount);
        let encoded = serde_cbor::to_vec(&expected).unwrap();
        assert_eq!(serde_cbor::from_slice::<Value>(&encoded).unwrap(), expected_wire(amount));
        assert_eq!(serde_cbor::from_slice::<SuggestedPostPaid>(&encoded).unwrap(), expected);
    }
}

#[test]
fn cbor_rejects_a_manually_encoded_negative_on_decode() {
    let encoded = serde_cbor::to_vec(&ton(Some(-1))).unwrap();
    assert_eq!(serde_cbor::from_slice::<Value>(&encoded).unwrap(), expected_wire(Some(-1)));
    let error = serde_cbor::from_slice::<SuggestedPostPaid>(&encoded).unwrap_err();
    assert!(error.to_string().contains("paid amount cannot be negative"), "{error}");
}
