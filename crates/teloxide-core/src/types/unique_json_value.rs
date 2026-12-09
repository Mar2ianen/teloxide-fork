use serde::{
    de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor},
    Deserialize,
};
use serde_json::{Number, Value};

/// JSON value deserializer that rejects duplicate decoded object keys
/// recursively.
///
/// `serde_json::Value` keeps only one value for a duplicate key. Wire
/// discriminators and extension ownership must be decided before that
/// information is lost.
pub(crate) struct UniqueJsonValue(pub(crate) Value);

impl<'de> Deserialize<'de> for UniqueJsonValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(UniqueValueVisitor { owned_string: None }).map(Self)
    }
}

/// A map key read through `deserialize_identifier`, so identifier-keyed
/// formats (RON struct forms) work next to quoted string keys (JSON, CBOR).
struct LenientKey(String);

impl<'de> Deserialize<'de> for LenientKey {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct KeyVisitor;

        impl<'de> Visitor<'de> for KeyVisitor {
            type Value = LenientKey;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a map key")
            }

            fn visit_borrowed_str<E: de::Error>(self, key: &'de str) -> Result<Self::Value, E> {
                Ok(LenientKey(key.to_owned()))
            }

            fn visit_str<E: de::Error>(self, key: &str) -> Result<Self::Value, E> {
                Ok(LenientKey(key.to_owned()))
            }

            fn visit_string<E: de::Error>(self, key: String) -> Result<Self::Value, E> {
                Ok(LenientKey(key))
            }
        }

        deserializer.deserialize_identifier(KeyVisitor)
    }
}

struct UniqueValueVisitor<'a> {
    /// Set when this visitor's own top-level value arrives as an owned
    /// `String` visit. Used by the enclosing map to recognize genuine
    /// `arbitrary_precision` number markers (see `visit_map`).
    owned_string: Option<&'a std::cell::Cell<bool>>,
}

impl<'de> Visitor<'de> for UniqueValueVisitor<'_> {
    type Value = Value;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("a JSON value with unique decoded object keys")
    }

    fn visit_bool<E>(self, value: bool) -> Result<Self::Value, E> {
        Ok(Value::Bool(value))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E> {
        Ok(Value::Number(value.into()))
    }

    fn visit_i128<E>(self, value: i128) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Number::deserialize(de::value::I128Deserializer::<E>::new(value)).map(Value::Number)
    }

    fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E> {
        Ok(Value::Number(value.into()))
    }

    fn visit_u128<E>(self, value: u128) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Number::deserialize(de::value::U128Deserializer::<E>::new(value)).map(Value::Number)
    }

    fn visit_f64<E>(self, value: f64) -> Result<Self::Value, E> {
        Ok(Number::from_f64(value).map_or(Value::Null, Value::Number))
    }

    fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
        if let Some(cell) = self.owned_string {
            cell.set(true);
        }
        Ok(Value::String(value.to_owned()))
    }

    fn visit_borrowed_str<E: de::Error>(self, value: &'de str) -> Result<Self::Value, E> {
        Ok(Value::String(value.to_owned()))
    }

    fn visit_string<E>(self, value: String) -> Result<Self::Value, E> {
        if let Some(cell) = self.owned_string {
            cell.set(true);
        }
        Ok(Value::String(value))
    }

    fn visit_none<E>(self) -> Result<Self::Value, E> {
        Ok(Value::Null)
    }

    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        UniqueValueSeed { owned_string: self.owned_string }.deserialize(deserializer)
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(Value::Null)
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut values = Vec::new();
        while let Some(value) =
            sequence.next_element_seed(UniqueValueSeed { owned_string: None })?
        {
            values.push(value);
        }
        Ok(Value::Array(values))
    }

    fn visit_map<A>(self, mut object: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut values = serde_json::Map::new();
        let flavor = std::cell::Cell::new(false);
        let mut owned_string = false;
        while let Some(LenientKey(key)) = object.next_key::<LenientKey>()? {
            if values.contains_key(&key) {
                return Err(de::Error::custom("duplicate decoded JSON object key"));
            }
            let seed_owned_string = if values.is_empty() { Some(&flavor) } else { None };
            let value =
                object.next_value_seed(UniqueValueSeed { owned_string: seed_owned_string })?;
            if values.is_empty() {
                owned_string = flavor.get();
            }
            values.insert(key, value);
        }

        // Delegate number reconstruction to serde_json instead of spelling
        // or interpreting its private arbitrary-precision marker here, but
        // only for the genuine shape: with `arbitrary_precision`, a genuine
        // number token arrives as a singleton marker map whose inner value
        // comes from an owned-string deserializer, while the same object
        // written literally in JSON text arrives from the stream parser
        // (`visit_borrowed_str`/`visit_str`). Gating on the owned visit
        // keeps literal marker objects as objects everywhere this buffer
        // feeds typed decoding. The flavor is a serde_json presentation
        // detail, not a Serde contract: formats that present every string
        // as owned (and already-materialized `Value` input) reconstruct
        // literal markers too — see the module boundary note.
        if values.len() == 1 && owned_string {
            if let Ok(number) = Number::deserialize(&values) {
                return Ok(Value::Number(number));
            }
        }

        Ok(Value::Object(values))
    }
}

struct UniqueValueSeed<'a> {
    owned_string: Option<&'a std::cell::Cell<bool>>,
}

impl<'de> DeserializeSeed<'de> for UniqueValueSeed<'_> {
    type Value = Value;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(UniqueValueVisitor { owned_string: self.owned_string })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_serde_json_number_semantics() {
        let wire = r#"{"values":[-1,0,1.25,184467440737095516161234]}"#;
        let expected = serde_json::from_str::<Value>(wire).unwrap();
        let actual = serde_json::from_str::<UniqueJsonValue>(wire).unwrap();

        assert_eq!(actual.0, expected);
    }

    #[test]
    fn rejects_recursively_duplicated_decoded_keys() {
        assert!(
            serde_json::from_str::<UniqueJsonValue>(r#"{"nested":[{"x":1,"\u0078":2}]}"#).is_err()
        );
    }

    #[test]
    fn raw_value_marker_is_an_ordinary_key_not_a_reparse_instruction() {
        let wire = r#"{"future_content":{"$serde_json::private::RawValue":"{\"x\":1,\"x\":2}"}}"#;
        let expected = serde_json::json!({
            "future_content": {
                "$serde_json::private::RawValue": "{\"x\":1,\"x\":2}"
            }
        });

        assert_eq!(serde_json::from_str::<UniqueJsonValue>(wire).unwrap().0, expected);
    }

    #[test]
    fn private_number_marker_is_an_ordinary_key_in_any_position() {
        let mut expected = serde_json::Map::new();
        expected
            .insert("$serde_json::private::Number".to_owned(), Value::String("123.5".to_owned()));
        expected.insert("x".to_owned(), Value::Number(1.into()));
        let expected = Value::Object(expected);

        for wire in [
            r#"{"$serde_json::private::Number":"123.5","x":1}"#,
            r#"{"x":1,"$serde_json::private::Number":"123.5"}"#,
        ] {
            assert_eq!(serde_json::from_str::<UniqueJsonValue>(wire).unwrap().0, expected);
        }

        // A literal singleton marker object stays an ordinary object in
        // both serde_json modes; only genuine number tokens (which arrive
        // through the owned-string inner visit under `arbitrary_precision`,
        // covered by `preserves_serde_json_number_semantics`) reconstruct.
        let singleton = r#"{"$serde_json::private::Number":"123.5"}"#;
        let mut only = serde_json::Map::new();
        only.insert("$serde_json::private::Number".to_owned(), Value::String("123.5".to_owned()));
        assert_eq!(
            serde_json::from_str::<UniqueJsonValue>(singleton).unwrap().0,
            Value::Object(only)
        );
    }

    #[test]
    fn literal_marker_object_is_not_coerced_at_typed_fields() {
        use crate::types::Message;

        // A marker-shaped object where a timestamp belongs must not become
        // a number through this buffer on the way into typed decoding.
        let wire = r#"{"message_id":7,"date":{"$serde_json::private::Number":"1700000000"},"chat":{"id":42,"type":"private","first_name":"Fixture"},"from":{"id":7,"is_bot":false,"first_name":"Ann"},"text":"fixture"}"#;
        assert!(serde_json::from_str::<Message>(wire).is_err());

        // The same shape in an unknown extension field is preserved as an
        // object rather than coerced to a number. (Under
        // `arbitrary_precision` the extension lands in `api_kwargs` as a
        // `serde_json::Value`, whose own reconstruction normalizes it —
        // the documented already-materialized boundary.)
        let wire = r#"{"message_id":7,"date":1700000000,"chat":{"id":42,"type":"private","first_name":"Fixture"},"from":{"id":7,"is_bot":false,"first_name":"Ann"},"future_content":{"$serde_json::private::Number":"42"},"text":"fixture"}"#;
        let message: Message = serde_json::from_str(wire).unwrap();
        let encoded = serde_json::to_string(&message).unwrap();
        // Whether the already-materialized `Value` layer reconstructs
        // marker objects depends on the AP feature being unified into this
        // build; detect it from serde_json itself instead of cfg.
        let value_normalizes_markers = matches!(
            serde_json::from_str::<Value>(r#"{"$serde_json::private::Number":"1"}"#),
            Ok(Value::Number(_))
        );
        if value_normalizes_markers {
            assert!(encoded.contains(r#""future_content":42"#), "{encoded}");
        } else {
            assert!(
                encoded.contains(r#""future_content":{"$serde_json::private::Number":"42"}"#),
                "{encoded}"
            );
        }
    }

    #[test]
    fn rejects_duplicate_private_number_markers() {
        let wire =
            r#"{"$serde_json::private::Number":"1","\u0024serde_json::private::Number":"2"}"#;
        assert!(serde_json::from_str::<UniqueJsonValue>(wire).is_err());
    }
}
