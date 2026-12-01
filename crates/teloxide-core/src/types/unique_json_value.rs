use std::collections::HashSet;

use serde::{
    de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor},
    Deserialize,
};
use serde_json::Value;

/// JSON value parser that rejects duplicate decoded object keys recursively.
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
        deserializer.deserialize_any(UniqueValueVisitor).map(Self)
    }
}

struct UniqueValueVisitor;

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
        serde_json::Number::deserialize(de::value::I128Deserializer::<E>::new(value))
            .map(Value::Number)
    }

    fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E> {
        Ok(Value::Number(value.into()))
    }

    fn visit_u128<E>(self, value: u128) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        serde_json::Number::deserialize(de::value::U128Deserializer::<E>::new(value))
            .map(Value::Number)
    }

    fn visit_f64<E>(self, value: f64) -> Result<Self::Value, E> {
        Ok(serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number))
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
        UniqueValueSeed.deserialize(deserializer)
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(Value::Null)
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut values = Vec::new();
        while let Some(value) = sequence.next_element_seed(UniqueValueSeed)? {
            values.push(value);
        }
        Ok(Value::Array(values))
    }

    fn visit_map<A>(self, mut object: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let Some(first_key) = object.next_key::<String>()? else {
            return Ok(Value::Object(Default::default()));
        };

        // serde_json may use this private one-entry map to deliver numbers
        // outside the built-in integer/f64 range when `arbitrary_precision`
        // is enabled. Round-trip just this map through Value so the dependency
        // decides whether the marker is special under its compiled features.
        // The RawValue marker is deliberately not special-cased: it is an
        // ordinary JSON key here, so string contents cannot bypass recursive
        // duplicate-key validation.
        if first_key == "$serde_json::private::Number" {
            let first_value = object.next_value_seed(UniqueValueSeed)?;
            let mut singleton = serde_json::Map::new();
            singleton.insert(first_key.clone(), first_value);
            let singleton =
                serde_json::to_string(&Value::Object(singleton)).map_err(de::Error::custom)?;
            let first = serde_json::from_str::<Value>(&singleton).map_err(de::Error::custom)?;

            if matches!(&first, Value::Number(_)) {
                if object.next_key::<de::IgnoredAny>()?.is_some() {
                    return Err(de::Error::custom("invalid arbitrary-precision JSON number"));
                }
                return Ok(first);
            }

            let Value::Object(mut values) = first else {
                unreachable!("a single-field object deserializes as an object or special number");
            };
            let mut keys = HashSet::from([first_key]);
            while let Some(key) = object.next_key::<String>()? {
                if !keys.insert(key.clone()) {
                    return Err(de::Error::custom("duplicate decoded JSON object key"));
                }
                let value = object.next_value_seed(UniqueValueSeed)?;
                values.insert(key, value);
            }
            return Ok(Value::Object(values));
        }

        let mut values = serde_json::Map::new();
        let mut keys = HashSet::from([first_key.clone()]);
        let first_value = object.next_value_seed(UniqueValueSeed)?;
        values.insert(first_key, first_value);

        while let Some(key) = object.next_key::<String>()? {
            if !keys.insert(key.clone()) {
                return Err(de::Error::custom("duplicate decoded JSON object key"));
            }
            let value = object.next_value_seed(UniqueValueSeed)?;
            values.insert(key, value);
        }

        Ok(Value::Object(values))
    }
}

struct UniqueValueSeed;

impl<'de> DeserializeSeed<'de> for UniqueValueSeed {
    type Value = Value;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(UniqueValueVisitor)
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
    fn private_number_marker_matches_serde_json_feature_semantics() {
        let wire = r#"{"$serde_json::private::Number":"123.5"}"#;
        let expected = serde_json::from_str::<Value>(wire).unwrap();

        assert_eq!(serde_json::from_str::<UniqueJsonValue>(wire).unwrap().0, expected);
    }
}
