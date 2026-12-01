use std::collections::HashSet;

use serde::{
    de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor},
    Deserialize,
};
use serde_json::{Number, Value};

/// Parses JSON while rejecting duplicate decoded object keys recursively.
///
/// Parsing the original tokens avoids collisions with private map encodings
/// used by Serde deserializers for values such as arbitrary-precision numbers.
pub(crate) fn parse_unique_json(raw: &str) -> Result<Value, String> {
    let mut parser = JsonValueParser { input: raw, offset: 0 };
    let value = parser.parse_value(0)?;
    parser.skip_whitespace();
    if parser.offset != raw.len() {
        return Err("trailing characters after JSON value".to_owned());
    }
    Ok(value)
}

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
        let mut values = serde_json::Map::new();
        let mut keys = HashSet::new();
        while let Some(key) = object.next_key::<String>()? {
            if !keys.insert(key.clone()) {
                return Err(de::Error::custom("duplicate decoded JSON object key"));
            }
            let value = object.next_value_seed(UniqueValueSeed)?;
            values.insert(key, value);
        }

        // With `arbitrary_precision`, serde_json represents a number outside
        // the built-in integer/f64 range as a one-entry map. Round-trip only
        // that exact shape through serde_json so it can apply its feature-aware
        // number handling. Maps with additional fields remain ordinary objects
        // regardless of where the private-looking key occurs.
        if values.len() == 1 && values.contains_key("$serde_json::private::Number") {
            let value =
                serde_json::from_value(Value::Object(values.clone())).map_err(de::Error::custom)?;
            if matches!(value, Value::Number(_)) {
                return Ok(value);
            }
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

struct JsonValueParser<'a> {
    input: &'a str,
    offset: usize,
}

impl JsonValueParser<'_> {
    const MAX_DEPTH: usize = 128;

    fn parse_value(&mut self, depth: usize) -> Result<Value, String> {
        self.skip_whitespace();
        if depth > Self::MAX_DEPTH {
            return Err("JSON nesting limit exceeded".to_owned());
        }

        match self.peek() {
            Some(b'n') => {
                self.consume_literal("null")?;
                Ok(Value::Null)
            }
            Some(b't') => {
                self.consume_literal("true")?;
                Ok(Value::Bool(true))
            }
            Some(b'f') => {
                self.consume_literal("false")?;
                Ok(Value::Bool(false))
            }
            Some(b'"') => self.parse_string().map(Value::String),
            Some(b'[') => self.parse_array(depth),
            Some(b'{') => self.parse_object(depth),
            Some(b'-' | b'0'..=b'9') => self.parse_number().map(Value::Number),
            Some(_) => Err("invalid JSON value".to_owned()),
            None => Err("unexpected end of JSON input".to_owned()),
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<Value, String> {
        self.offset += 1; // [
        self.skip_whitespace();
        let mut values = Vec::new();
        if self.consume_if(b']') {
            return Ok(Value::Array(values));
        }

        loop {
            values.push(self.parse_value(depth + 1)?);
            self.skip_whitespace();
            if self.consume_if(b']') {
                return Ok(Value::Array(values));
            }
            self.expect(b',')?;
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<Value, String> {
        self.offset += 1; // {
        self.skip_whitespace();
        let mut values = serde_json::Map::new();
        let mut keys = HashSet::new();
        if self.consume_if(b'}') {
            return Ok(Value::Object(values));
        }

        loop {
            self.skip_whitespace();
            if self.peek() != Some(b'"') {
                return Err("JSON object key must be a string".to_owned());
            }
            let key = self.parse_string()?;
            if !keys.insert(key.clone()) {
                return Err("duplicate decoded JSON object key".to_owned());
            }
            self.skip_whitespace();
            self.expect(b':')?;
            let value = self.parse_value(depth + 1)?;
            values.insert(key, value);

            self.skip_whitespace();
            if self.consume_if(b'}') {
                return Ok(Value::Object(values));
            }
            self.expect(b',')?;
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        let start = self.offset;
        self.expect(b'"')?;
        let mut escaped = false;

        while let Some(byte) = self.peek() {
            self.offset += 1;
            if escaped {
                escaped = false;
                continue;
            }

            match byte {
                b'\\' => escaped = true,
                b'"' => {
                    return serde_json::from_str(&self.input[start..self.offset])
                        .map_err(|_| "invalid JSON string".to_owned());
                }
                0..=0x1f => return Err("control character in JSON string".to_owned()),
                _ => {}
            }
        }

        Err("unterminated JSON string".to_owned())
    }

    fn parse_number(&mut self) -> Result<Number, String> {
        let start = self.offset;
        while let Some(byte) = self.peek() {
            if matches!(byte, b',' | b']' | b'}' | b' ' | b'\t' | b'\n' | b'\r') {
                break;
            }
            self.offset += 1;
        }

        serde_json::from_str(&self.input[start..self.offset])
            .map_err(|_| "invalid JSON number".to_owned())
    }

    fn consume_literal(&mut self, literal: &str) -> Result<(), String> {
        let end = self.offset + literal.len();
        if self.input.get(self.offset..end) != Some(literal) {
            return Err("invalid JSON literal".to_owned());
        }
        self.offset = end;
        Ok(())
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.offset += 1;
        }
    }

    fn expect(&mut self, expected: u8) -> Result<(), String> {
        if self.consume_if(expected) {
            Ok(())
        } else {
            Err("invalid JSON structure".to_owned())
        }
    }

    fn consume_if(&mut self, expected: u8) -> bool {
        if self.peek() == Some(expected) {
            self.offset += 1;
            true
        } else {
            false
        }
    }

    fn peek(&self) -> Option<u8> {
        self.input.as_bytes().get(self.offset).copied()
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
        assert_eq!(parse_unique_json(wire).unwrap(), expected);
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
        let mut expected_with_x = serde_json::Map::new();
        expected_with_x
            .insert("$serde_json::private::Number".to_owned(), Value::String("123.5".to_owned()));
        expected_with_x.insert("x".to_owned(), Value::Number(1.into()));
        let expected_with_x = Value::Object(expected_with_x);

        for wire in [
            r#"{"$serde_json::private::Number":"123.5","x":1}"#,
            r#"{"x":1,"$serde_json::private::Number":"123.5"}"#,
        ] {
            assert_eq!(serde_json::from_str::<UniqueJsonValue>(wire).unwrap().0, expected_with_x);
        }

        let singleton = r#"{"$serde_json::private::Number":"123.5"}"#;
        assert_eq!(
            serde_json::from_str::<UniqueJsonValue>(singleton).unwrap().0,
            serde_json::from_str::<Value>(singleton).unwrap()
        );
        assert_eq!(
            parse_unique_json(singleton).unwrap(),
            serde_json::json!({"$serde_json::private::Number":"123.5"})
        );
    }

    #[test]
    fn rejects_duplicate_private_number_markers() {
        let wire =
            r#"{"$serde_json::private::Number":"1","\u0024serde_json::private::Number":"2"}"#;
        assert!(serde_json::from_str::<UniqueJsonValue>(wire).is_err());
        assert!(parse_unique_json(wire).is_err());
    }
}
