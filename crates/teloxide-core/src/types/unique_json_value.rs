use serde::{
    de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor},
    Deserialize,
};
use serde_json::{Number, Value};
use std::collections::HashSet;

/// JSON value deserializer that rejects duplicate decoded object keys
/// recursively.
///
/// `serde_json::Value` keeps only one value for a duplicate key. Wire
/// discriminators and extension ownership must be decided before that
/// information is lost.
pub(crate) struct UniqueJsonValue(pub(crate) Value);

/// Validates that every JSON object in `text` uses unique decoded keys,
/// without building a `Value` tree.
pub(crate) fn validate_unique_json_keys(text: &str) -> serde_json::Result<()> {
    serde_json::from_str::<ValidatedJson>(text).map(|_| ())
}

struct ValidatedJson;

impl<'de> Deserialize<'de> for ValidatedJson {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(ValidatedValueVisitor)
    }
}

struct ValidatedValueVisitor;

impl<'de> Visitor<'de> for ValidatedValueVisitor {
    type Value = ValidatedJson;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("a JSON value with unique decoded object keys")
    }

    fn visit_bool<E>(self, _value: bool) -> Result<Self::Value, E> {
        Ok(ValidatedJson)
    }

    fn visit_i64<E>(self, _value: i64) -> Result<Self::Value, E> {
        Ok(ValidatedJson)
    }

    fn visit_i128<E>(self, _value: i128) -> Result<Self::Value, E> {
        Ok(ValidatedJson)
    }

    fn visit_u64<E>(self, _value: u64) -> Result<Self::Value, E> {
        Ok(ValidatedJson)
    }

    fn visit_u128<E>(self, _value: u128) -> Result<Self::Value, E> {
        Ok(ValidatedJson)
    }

    fn visit_f64<E>(self, _value: f64) -> Result<Self::Value, E> {
        Ok(ValidatedJson)
    }

    fn visit_str<E>(self, _value: &str) -> Result<Self::Value, E> {
        Ok(ValidatedJson)
    }

    fn visit_string<E>(self, _value: String) -> Result<Self::Value, E> {
        Ok(ValidatedJson)
    }

    fn visit_none<E>(self) -> Result<Self::Value, E> {
        Ok(ValidatedJson)
    }

    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        ValidatedJson::deserialize(deserializer)
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(ValidatedJson)
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        while sequence.next_element::<ValidatedJson>()?.is_some() {}
        Ok(ValidatedJson)
    }

    fn visit_map<A>(self, mut object: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut keys = HashSet::new();
        while let Some(key) = object.next_key::<String>()? {
            if !keys.insert(key) {
                return Err(de::Error::custom("duplicate decoded JSON object key"));
            }
            object.next_value::<ValidatedJson>()?;
        }
        Ok(ValidatedJson)
    }
}

impl<'de> Deserialize<'de> for UniqueJsonValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let human_readable = deserializer.is_human_readable();
        deserializer.deserialize_any(UniqueValueVisitor { human_readable }).map(Self)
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

struct UniqueValueVisitor {
    human_readable: bool,
}

impl<'de> Visitor<'de> for UniqueValueVisitor {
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
        Ok(Value::String(value.to_owned()))
    }

    fn visit_string<E>(self, value: String) -> Result<Self::Value, E> {
        Ok(Value::String(value))
    }

    fn visit_none<E>(self) -> Result<Self::Value, E> {
        Ok(Value::Null)
    }

    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        UniqueValueSeed { human_readable: self.human_readable }.deserialize(deserializer)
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
            sequence.next_element_seed(UniqueValueSeed { human_readable: self.human_readable })?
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
        while let Some(LenientKey(key)) = object.next_key::<LenientKey>()? {
            if values.contains_key(&key) {
                return Err(de::Error::custom("duplicate decoded JSON object key"));
            }
            let value =
                object.next_value_seed(UniqueValueSeed { human_readable: self.human_readable })?;
            values.insert(key, value);
        }

        // Delegate number reconstruction to serde_json instead of spelling
        // or interpreting its private arbitrary-precision marker here.
        if crate::types::message_policy::should_attempt_json_number_reconstruction(
            self.human_readable,
            values.len(),
        ) {
            if let Ok(number) = Number::deserialize(&values) {
                return Ok(Value::Number(number));
            }
        }

        Ok(Value::Object(values))
    }
}

struct UniqueValueSeed {
    human_readable: bool,
}

impl<'de> DeserializeSeed<'de> for UniqueValueSeed {
    type Value = Value;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(UniqueValueVisitor { human_readable: self.human_readable })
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
        assert!(validate_unique_json_keys(r#"{"nested":[{"x":1,"\u0078":2}]}"#).is_err());
        assert!(validate_unique_json_keys(r#"{"nested":[{"x":1,"y":2}]}"#).is_ok());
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

        let singleton = r#"{"$serde_json::private::Number":"123.5"}"#;
        assert_eq!(
            serde_json::from_str::<UniqueJsonValue>(singleton).unwrap().0,
            serde_json::from_str::<Value>(singleton).unwrap()
        );
    }

    #[test]
    fn rejects_duplicate_private_number_markers() {
        let wire =
            r#"{"$serde_json::private::Number":"1","\u0024serde_json::private::Number":"2"}"#;
        assert!(serde_json::from_str::<UniqueJsonValue>(wire).is_err());
    }
}
