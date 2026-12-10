#![cfg(feature = "cbor-serializer")]

use serde_cbor::Value as CborValue;
use teloxide::types::{SuggestedPostPaid, Update, UpdateKind};

fn object<const N: usize>(entries: [(&'static str, CborValue); N]) -> CborValue {
    CborValue::Map(
        entries.into_iter().map(|(key, value)| (CborValue::Text(key.to_owned()), value)).collect(),
    )
}

fn field<'a>(value: &'a CborValue, name: &str) -> Option<&'a CborValue> {
    match value {
        CborValue::Map(entries) => entries.iter().find_map(|(key, value)| match key {
            CborValue::Text(key) if key == name => Some(value),
            _ => None,
        }),
        _ => None,
    }
}

fn paid(currency: &str, amount: Option<i64>) -> SuggestedPostPaid {
    SuggestedPostPaid {
        suggested_post_message: None,
        currency: currency.to_owned(),
        amount,
        star_amount: None,
    }
}

#[test]
fn cbor_round_trips_ton_amounts_beyond_u32_max() {
    for amount in
        [i64::from(u32::MAX) - 1, i64::from(u32::MAX), i64::from(u32::MAX) + 1, 10_000_000_000_000]
    {
        let info = paid("TON", Some(amount));
        let wire = serde_cbor::to_vec(&info).unwrap();
        let value = serde_cbor::from_slice::<CborValue>(&wire).unwrap();

        assert_eq!(field(&value, "amount"), Some(&CborValue::Integer(amount.into())));
        assert_eq!(serde_cbor::from_slice::<SuggestedPostPaid>(&wire).unwrap(), info);
    }
}

#[test]
fn cbor_xtr_payment_without_amount_keeps_fields_omitted() {
    let info = paid("XTR", None);
    let wire = serde_cbor::to_vec(&info).unwrap();
    let value = serde_cbor::from_slice::<CborValue>(&wire).unwrap();

    assert_eq!(field(&value, "amount"), None);
    assert_eq!(field(&value, "star_amount"), None);
    assert_eq!(serde_cbor::from_slice::<SuggestedPostPaid>(&wire).unwrap(), info);
}

#[test]
fn cbor_update_round_trips_a_ton_payment_above_u32_max() {
    let wire = object([
        ("update_id", CborValue::Integer(42)),
        (
            "message",
            object([
                ("message_id", CborValue::Integer(27)),
                ("date", CborValue::Integer(1_721_162_577)),
                (
                    "chat",
                    object([
                        ("id", CborValue::Integer(-1_002_236_736_395)),
                        ("title", CborValue::Text("Test".to_owned())),
                        ("type", CborValue::Text("channel".to_owned())),
                    ]),
                ),
                (
                    "suggested_post_paid",
                    object([
                        ("currency", CborValue::Text("TON".to_owned())),
                        ("amount", CborValue::Integer(4_294_967_296)),
                    ]),
                ),
            ]),
        ),
    ]);

    let update = serde_cbor::from_slice::<Update>(&serde_cbor::to_vec(&wire).unwrap()).unwrap();
    let UpdateKind::Message(message) = &update.kind else {
        panic!("expected a message update");
    };
    let info = message.suggested_post_paid().unwrap();
    assert_eq!(info.currency, "TON");
    assert_eq!(info.amount, Some(4_294_967_296));

    let round_trip =
        serde_cbor::from_slice::<Update>(&serde_cbor::to_vec(&update).unwrap()).unwrap();
    let UpdateKind::Message(message) = round_trip.kind else {
        panic!("expected a message update");
    };
    assert_eq!(message.suggested_post_paid().unwrap().amount, Some(4_294_967_296));
}

#[test]
fn cbor_still_rejects_negative_amounts() {
    let wire = object([
        ("currency", CborValue::Text("TON".to_owned())),
        ("amount", CborValue::Integer(-1)),
    ]);
    let bytes = serde_cbor::to_vec(&wire).unwrap();
    let error = serde_cbor::from_slice::<SuggestedPostPaid>(&bytes).unwrap_err();
    assert!(error.to_string().contains("paid amount cannot be negative"), "{error}");
}
