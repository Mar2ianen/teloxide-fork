#![cfg(feature = "cbor-serializer")]

use serde_cbor::{from_slice, to_vec, Value};
use teloxide::types::{InaccessibleMessage, MaybeInaccessibleMessage};

const INACCESSIBLE_MESSAGE: &str = r#"{
    "chat": {"id": 42, "first_name": "Вадим", "type": "private"},
    "message_id": 4,
    "date": 0
}"#;

const REGULAR_MESSAGE: &str = r#"{
    "chat": {"id": 42, "first_name": "Вадим", "type": "private"},
    "message_id": 4,
    "date": 1567927221
}"#;

fn date_of(value: &Value) -> Option<i128> {
    match value {
        Value::Map(entries) => entries.iter().find_map(|(key, value)| match (key, value) {
            (Value::Text(name), Value::Integer(date)) if name == "date" => Some(*date),
            _ => None,
        }),
        _ => None,
    }
}

#[test]
fn inaccessible_message_cbor_round_trips_with_the_zero_date() {
    let message: InaccessibleMessage = serde_json::from_str(INACCESSIBLE_MESSAGE).unwrap();
    let wire = to_vec(&message).unwrap();

    assert_eq!(date_of(&from_slice::<Value>(&wire).unwrap()), Some(0));
    assert_eq!(from_slice::<InaccessibleMessage>(&wire).unwrap(), message);
}

#[test]
fn inaccessible_variant_cbor_round_trips_with_the_zero_date() {
    let message: MaybeInaccessibleMessage = serde_json::from_str(INACCESSIBLE_MESSAGE).unwrap();
    let wire = to_vec(&message).unwrap();

    assert_eq!(date_of(&from_slice::<Value>(&wire).unwrap()), Some(0));
    assert_eq!(from_slice::<MaybeInaccessibleMessage>(&wire).unwrap(), message);
}

#[test]
fn regular_variant_cbor_round_trips_without_changing_the_date() {
    let message: MaybeInaccessibleMessage = serde_json::from_str(REGULAR_MESSAGE).unwrap();
    let wire = to_vec(&message).unwrap();

    assert_eq!(date_of(&from_slice::<Value>(&wire).unwrap()), Some(1567927221));
    assert_eq!(from_slice::<MaybeInaccessibleMessage>(&wire).unwrap(), message);
}
