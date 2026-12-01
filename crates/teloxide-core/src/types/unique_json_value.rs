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
        Value::deserialize(UniqueJsonDeserializer(deserializer)).map(Self)
    }
}

struct UniqueJsonDeserializer<D>(D);

impl<'de, D> Deserializer<'de> for UniqueJsonDeserializer<D>
where
    D: Deserializer<'de>,
{
    type Error = D::Error;

    fn deserialize_any<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        self.0.deserialize_any(UniqueJsonVisitor(visitor))
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple tuple_struct
        map struct enum identifier ignored_any
    }
}

struct UniqueJsonVisitor<V>(V);

macro_rules! delegate_visit {
    ($($method:ident($value_type:ty)),* $(,)?) => {
        $(
            fn $method<E>(self, value: $value_type) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                self.0.$method(value)
            }
        )*
    };
}

impl<'de, V> Visitor<'de> for UniqueJsonVisitor<V>
where
    V: Visitor<'de>,
{
    type Value = V::Value;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.expecting(formatter)
    }

    delegate_visit! {
        visit_bool(bool),
        visit_i8(i8),
        visit_i16(i16),
        visit_i32(i32),
        visit_i64(i64),
        visit_i128(i128),
        visit_u8(u8),
        visit_u16(u16),
        visit_u32(u32),
        visit_u64(u64),
        visit_u128(u128),
        visit_f32(f32),
        visit_f64(f64),
        visit_char(char),
        visit_str(&str),
        visit_string(String),
        visit_bytes(&[u8]),
        visit_byte_buf(Vec<u8>),
    }

    fn visit_none<E>(self) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        self.0.visit_none()
    }

    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        self.0.visit_some(UniqueJsonDeserializer(deserializer))
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        self.0.visit_unit()
    }

    fn visit_newtype_struct<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        self.0.visit_newtype_struct(UniqueJsonDeserializer(deserializer))
    }

    fn visit_seq<A>(self, sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        self.0.visit_seq(UniqueJsonSeqAccess(sequence))
    }

    fn visit_map<A>(self, map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        self.0.visit_map(UniqueJsonMapAccess {
            inner: map,
            keys: HashSet::new(),
            has_pending_value: false,
        })
    }
}

struct UniqueJsonSeqAccess<A>(A);

impl<'de, A> SeqAccess<'de> for UniqueJsonSeqAccess<A>
where
    A: SeqAccess<'de>,
{
    type Error = A::Error;

    fn next_element_seed<T>(&mut self, seed: T) -> Result<Option<T::Value>, Self::Error>
    where
        T: DeserializeSeed<'de>,
    {
        self.0.next_element_seed(UniqueJsonSeed(seed))
    }

    fn size_hint(&self) -> Option<usize> {
        self.0.size_hint()
    }
}

struct UniqueJsonMapAccess<A> {
    inner: A,
    keys: HashSet<String>,
    has_pending_value: bool,
}

impl<'de, A> MapAccess<'de> for UniqueJsonMapAccess<A>
where
    A: MapAccess<'de>,
{
    type Error = A::Error;

    fn next_key_seed<K>(&mut self, seed: K) -> Result<Option<K::Value>, Self::Error>
    where
        K: DeserializeSeed<'de>,
    {
        let Some(key) = self.inner.next_key::<String>()? else {
            self.has_pending_value = false;
            return Ok(None);
        };

        if !self.keys.insert(key.clone()) {
            return Err(de::Error::custom(format!("duplicate decoded JSON key {key:?}")));
        }

        self.has_pending_value = true;
        seed.deserialize(de::value::StringDeserializer::<A::Error>::new(key)).map(Some)
    }

    fn next_value_seed<V>(&mut self, seed: V) -> Result<V::Value, Self::Error>
    where
        V: DeserializeSeed<'de>,
    {
        if !self.has_pending_value {
            return Err(de::Error::custom("JSON map value requested without a key"));
        }

        self.has_pending_value = false;
        self.inner.next_value_seed(UniqueJsonSeed(seed))
    }

    fn size_hint(&self) -> Option<usize> {
        self.inner.size_hint()
    }
}

struct UniqueJsonSeed<S>(S);

impl<'de, S> DeserializeSeed<'de> for UniqueJsonSeed<S>
where
    S: DeserializeSeed<'de>,
{
    type Value = S::Value;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        self.0.deserialize(UniqueJsonDeserializer(deserializer))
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
}
