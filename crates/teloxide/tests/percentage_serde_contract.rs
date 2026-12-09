#![cfg(feature = "cbor-serializer")]

use serde_cbor::{from_slice, to_vec, Value};
use teloxide::types::Percentage;

#[test]
fn percentage_cbor_accepts_the_documented_range_and_preserves_wire() {
    for value in 0..=100u8 {
        let wire = to_vec(&value).unwrap();
        let decoded = from_slice::<Percentage>(&wire).unwrap();

        assert_eq!(decoded.value(), value);
        assert_eq!(to_vec(&decoded).unwrap(), wire);
    }
}

#[test]
fn percentage_cbor_rejects_out_of_range_values() {
    for value in 101..=u8::MAX {
        let wire = to_vec(&value).unwrap();

        assert!(
            from_slice::<Percentage>(&wire).is_err(),
            "accepted out-of-range percentage {value}"
        );
    }
}

#[test]
fn percentage_cbor_rejects_non_u8_wire_values() {
    let cases = [
        Value::Integer(-1),
        Value::Integer(256),
        Value::Float(1.5),
        Value::Text("50".to_owned()),
        Value::Null,
    ];

    for value in cases {
        let wire = to_vec(&value).unwrap();

        assert!(from_slice::<Percentage>(&wire).is_err(), "accepted non-u8 CBOR value {value:?}");
    }
}
