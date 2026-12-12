#![cfg(feature = "cbor-serializer")]

use serde_cbor::Value as CborValue;
use teloxide::types::{ButtonRequest, KeyboardButton, KeyboardButtonPollType};

fn object<const N: usize>(entries: [(&'static str, CborValue); N]) -> CborValue {
    CborValue::Map(
        entries.into_iter().map(|(key, value)| (CborValue::Text(key.to_owned()), value)).collect(),
    )
}

fn encoded(value: &KeyboardButtonPollType) -> CborValue {
    serde_cbor::from_slice(&serde_cbor::to_vec(value).unwrap()).unwrap()
}

fn poll_button(poll: CborValue) -> CborValue {
    object([("text", CborValue::Text("Poll".to_owned())), ("request_poll", poll)])
}

#[test]
fn cbor_decodes_omitted_and_unknown_discriminators_as_any() {
    for entries in [
        vec![],
        vec![("type", CborValue::Text(String::new()))],
        vec![("type", CborValue::Text("future".to_owned()))],
    ] {
        let wire = serde_cbor::to_vec(&CborValue::Map(
            entries
                .into_iter()
                .map(|(key, value)| (CborValue::Text(key.to_owned()), value))
                .collect(),
        ))
        .unwrap();
        let decoded = serde_cbor::from_slice::<KeyboardButtonPollType>(&wire)
            .unwrap_or_else(|error| panic!("decode {wire:?}: {error}"));
        assert_eq!(decoded, KeyboardButtonPollType::Any);
    }

    for (name, expected) in
        [("quiz", KeyboardButtonPollType::Quiz), ("regular", KeyboardButtonPollType::Regular)]
    {
        let wire = object([("type", CborValue::Text(name.to_owned()))]);
        let decoded =
            serde_cbor::from_slice::<KeyboardButtonPollType>(&serde_cbor::to_vec(&wire).unwrap())
                .unwrap();
        assert_eq!(decoded, expected);
    }
}

#[test]
fn cbor_serialization_keeps_the_existing_wire_tag() {
    assert_eq!(
        encoded(&KeyboardButtonPollType::Quiz),
        object([("type", CborValue::Text("quiz".to_owned()))])
    );
    assert_eq!(
        encoded(&KeyboardButtonPollType::Regular),
        object([("type", CborValue::Text("regular".to_owned()))])
    );
    assert_eq!(
        encoded(&KeyboardButtonPollType::Any),
        object([("type", CborValue::Text(String::new()))])
    );
}

#[test]
fn cbor_keyboard_buttons_decode_and_round_trip_poll_requests() {
    for (poll, expected) in [
        (object([]), KeyboardButtonPollType::Any),
        (object([("type", CborValue::Text("quiz".to_owned()))]), KeyboardButtonPollType::Quiz),
        (
            object([("type", CborValue::Text("regular".to_owned()))]),
            KeyboardButtonPollType::Regular,
        ),
        (object([("type", CborValue::Text("future".to_owned()))]), KeyboardButtonPollType::Any),
    ] {
        let wire = serde_cbor::to_vec(&poll_button(poll.clone())).unwrap();
        let button = serde_cbor::from_slice::<KeyboardButton>(&wire)
            .unwrap_or_else(|error| panic!("decode button with poll {poll:?}: {error}"));
        assert_eq!(
            button.request,
            Some(Box::new(ButtonRequest::Poll(expected.clone()))),
            "{poll:?}"
        );

        let reencoded =
            serde_cbor::from_slice::<CborValue>(&serde_cbor::to_vec(&button).unwrap()).unwrap();
        assert_eq!(reencoded, poll_button(encoded(&expected)), "{poll:?}");
    }
}

#[test]
fn cbor_rejects_null_without_losing_legacy_string_sequences() {
    for value in [
        object([("type", CborValue::Null)]),
        CborValue::Array(vec![CborValue::Null]),
        CborValue::Array(vec![CborValue::Text("quiz".to_owned()), CborValue::Null]),
    ] {
        let wire = serde_cbor::to_vec(&value).unwrap();
        assert!(serde_cbor::from_slice::<KeyboardButtonPollType>(&wire).is_err(), "{value:?}");
    }
    let wire = serde_cbor::to_vec(&["quiz"]).unwrap();
    assert_eq!(
        serde_cbor::from_slice::<KeyboardButtonPollType>(&wire).unwrap(),
        KeyboardButtonPollType::Quiz,
    );
}
