#![cfg(feature = "cbor-serializer")]

use serde_cbor::Value;
use teloxide::types::{ExternalReplyInfo, ExternalReplyInfoKind};

fn object<const N: usize>(entries: [(&'static str, Value); N]) -> Value {
    Value::Map(
        entries.into_iter().map(|(key, value)| (Value::Text(key.to_owned()), value)).collect(),
    )
}

#[test]
fn native_cbor_preserves_opaque_and_fractional_reply_fields() {
    let origin = object([
        ("type", Value::Text("hidden_user".to_owned())),
        ("date", Value::Integer(0)),
        ("sender_user_name", Value::Text("Ada".to_owned())),
    ]);
    let future = object([("revision", Value::Integer(2))]);
    let meta = object([("origin", origin.clone()), ("future", future.clone())]);
    let location =
        object([("longitude", Value::Float(-73.9856564)), ("latitude", Value::Float(40.7484331))]);
    let known = object([("origin", origin), ("future", future), ("location", location)]);

    for (input, has_geo) in [(meta, false), (known, true)] {
        let wire = serde_cbor::to_vec(&input).unwrap();
        let reply: ExternalReplyInfo = serde_cbor::from_slice(&wire).unwrap();
        match &reply.kind {
            Some(ExternalReplyInfoKind::Location(location)) if has_geo => {
                assert_eq!(location.longitude, -73.9856564);
                assert_eq!(location.latitude, 40.7484331);
            }
            None if !has_geo => {}
            _ => panic!("unexpected content kind"),
        }
        assert_eq!(reply.api_kwargs.as_map()["future"]["revision"], 2);
        let output = serde_cbor::to_vec(&reply).unwrap();
        assert_eq!(serde_cbor::from_slice::<ExternalReplyInfo>(&output).unwrap(), reply);
    }
}
