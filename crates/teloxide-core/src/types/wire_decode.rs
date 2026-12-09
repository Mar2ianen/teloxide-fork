//! Private tagged-object helpers for the Rich input decoder.

use serde::{
    de::{self, DeserializeOwned, DeserializeSeed, MapAccess, Visitor},
    Deserialize, Deserializer,
};
use serde_json::{value::RawValue, Value};
use std::{
    collections::HashSet,
    fmt,
    hash::{Hash, Hasher},
    marker::PhantomData,
};

use super::unique_json_value::UniqueBinaryJsonValue;

/// A decoded object key that borrows the input string when the format allows
/// it. `HashSet<Key>` still rejects duplicates by decoded content.
#[derive(Clone)]
pub(crate) enum Key<'de> {
    Borrowed(&'de str),
    Owned(String),
}

impl<'de> Key<'de> {
    pub(crate) fn as_str(&self) -> &str {
        match self {
            Self::Borrowed(key) => key,
            Self::Owned(key) => key,
        }
    }

    pub(crate) fn into_owned(self) -> String {
        match self {
            Self::Borrowed(key) => key.to_owned(),
            Self::Owned(key) => key,
        }
    }
}

impl PartialEq for Key<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for Key<'_> {}

impl Hash for Key<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl fmt::Display for Key<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Key<'de> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct KeyVisitor;

        impl<'de> Visitor<'de> for KeyVisitor {
            type Value = Key<'de>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an object key")
            }

            fn visit_borrowed_str<E: de::Error>(self, key: &'de str) -> Result<Self::Value, E> {
                Ok(Key::Borrowed(key))
            }

            fn visit_str<E: de::Error>(self, key: &str) -> Result<Self::Value, E> {
                Ok(Key::Owned(key.to_owned()))
            }

            fn visit_string<E: de::Error>(self, key: String) -> Result<Self::Value, E> {
                Ok(Key::Owned(key))
            }
        }

        deserializer.deserialize_str(KeyVisitor)
    }
}

/// Map access that rejects repeated decoded keys before the payload decoder
/// sees them.
pub(crate) struct UniqueKeyMap<'de, A> {
    map: A,
    seen: HashSet<Key<'de>>,
}

impl<'de, A> UniqueKeyMap<'de, A> {
    pub(crate) fn new(map: A, reserved: &[&'static str]) -> Self {
        let mut seen = HashSet::with_capacity(reserved.len() + 8);
        seen.extend(reserved.iter().map(|key| Key::Borrowed(key)));
        Self { map, seen }
    }
}

impl<'de, A: MapAccess<'de>> MapAccess<'de> for UniqueKeyMap<'de, A> {
    type Error = A::Error;

    fn next_key_seed<K>(&mut self, seed: K) -> Result<Option<K::Value>, Self::Error>
    where
        K: DeserializeSeed<'de>,
    {
        let Some(key) = self.map.next_key::<Key<'de>>()? else {
            return Ok(None);
        };
        if !self.seen.insert(key.clone()) {
            return Err(de::Error::custom("duplicate decoded JSON object key"));
        }
        deserialize_key(seed, &key).map(Some)
    }

    fn next_value_seed<V>(&mut self, seed: V) -> Result<V::Value, Self::Error>
    where
        V: DeserializeSeed<'de>,
    {
        self.map.next_value_seed(seed)
    }
}

/// Passes a map key to the field seed without requiring an owned `String`.
///
/// JSON input lends its key string to the deserializer, so the common path
/// allocates nothing per key while duplicate detection still stores a borrow
/// in its set. Formats which cannot borrow a key use the owned branch.
fn deserialize_key<'de, S, E>(seed: S, key: &Key<'de>) -> Result<S::Value, E>
where
    S: DeserializeSeed<'de>,
    E: de::Error,
{
    match key {
        Key::Borrowed(key) => seed.deserialize(BorrowedKeyDeserializer(key, PhantomData)),
        Key::Owned(key) => seed.deserialize(EphemeralKeyDeserializer(key.as_str(), PhantomData)),
    }
}

struct BorrowedKeyDeserializer<'de, E>(&'de str, PhantomData<E>);

impl<'de, E: de::Error> Deserializer<'de> for BorrowedKeyDeserializer<'de, E> {
    type Error = E;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, E> {
        visitor.visit_borrowed_str(self.0)
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map struct enum identifier ignored_any
    }
}

struct EphemeralKeyDeserializer<'a, E>(&'a str, PhantomData<E>);

impl<'de, 'a, E: de::Error> Deserializer<'de> for EphemeralKeyDeserializer<'a, E> {
    type Error = E;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, E> {
        visitor.visit_str(self.0)
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map struct enum identifier ignored_any
    }
}

/// A field value that has not been assigned to a typed payload yet.
enum RawOrValue {
    Json(Box<RawValue>),
    Value(Value),
}

impl<'de> Deserialize<'de> for RawOrValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        if deserializer.is_human_readable() {
            Box::<RawValue>::deserialize(deserializer).map(Self::Json)
        } else {
            UniqueBinaryJsonValue::deserialize(deserializer)
                .map(|UniqueBinaryJsonValue(value)| Self::Value(value))
        }
    }
}

/// A map deserializer that preserves the original input's human-readable flag
/// across an intermediate [`MapAccess`] wrapper.
pub(crate) struct TaggedMapDeserializer<A> {
    map: A,
    human_readable: bool,
}

impl<A> TaggedMapDeserializer<A> {
    pub(crate) fn new(map: A, human_readable: bool) -> Self {
        Self { map, human_readable }
    }
}

impl<'de, A: MapAccess<'de>> Deserializer<'de> for TaggedMapDeserializer<A> {
    type Error = A::Error;

    fn is_human_readable(&self) -> bool {
        self.human_readable
    }

    fn deserialize_any<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        visitor.visit_map(self.map)
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map struct enum identifier ignored_any
    }
}

/// Late-tag replay keeps the original JSON tokens or a duplicate-checked
/// binary-format value. Leading tags bypass buffering entirely.
pub(crate) enum BufferedObject {
    Json(Vec<u8>),
    Value(Value),
}

impl BufferedObject {
    pub(crate) fn deserialize<T>(self) -> serde_json::Result<T>
    where
        T: DeserializeOwned,
    {
        match self {
            Self::Json(bytes) => serde_json::from_slice(&bytes),
            Self::Value(value) => serde_json::from_value(value),
        }
    }
}

pub(crate) fn buffer_until_tag<'de, A>(
    first_key: Key<'de>,
    mut map: A,
) -> Result<(String, BufferedObject), A::Error>
where
    A: MapAccess<'de>,
{
    let mut seen = HashSet::from([first_key.clone()]);
    let mut fields = vec![(first_key, map.next_value::<RawOrValue>()?)];
    let mut tag = None;
    while let Some(key) = map.next_key::<Key<'de>>()? {
        if !seen.insert(key.clone()) {
            return Err(de::Error::custom("duplicate decoded JSON object key"));
        }
        if key.as_str() == "type" {
            tag = Some(map.next_value::<String>()?);
        } else {
            fields.push((key, map.next_value()?));
        }
    }
    let tag = tag.ok_or_else(|| de::Error::missing_field("type"))?;

    if fields.iter().all(|(_, value)| matches!(value, RawOrValue::Value(_))) {
        let mut object = serde_json::Map::new();
        for (key, value) in fields {
            let RawOrValue::Value(value) = value else { unreachable!("checked above") };
            object.insert(key.into_owned(), value);
        }
        return Ok((tag, BufferedObject::Value(Value::Object(object))));
    }

    let mut bytes = vec![b'{'];
    for (index, (key, value)) in fields.into_iter().enumerate() {
        if index != 0 {
            bytes.push(b',');
        }
        serde_json::to_writer(&mut bytes, key.as_str()).map_err(de::Error::custom)?;
        bytes.push(b':');
        match value {
            RawOrValue::Json(raw) => bytes.extend_from_slice(raw.get().as_bytes()),
            RawOrValue::Value(value) => {
                serde_json::to_writer(&mut bytes, &value).map_err(de::Error::custom)?;
            }
        }
    }
    bytes.push(b'}');
    Ok((tag, BufferedObject::Json(bytes)))
}
