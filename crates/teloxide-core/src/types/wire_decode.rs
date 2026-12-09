//! Private helpers for streaming tagged wire decoding.
//!
//! Public types keep their existing Serde attributes. These helpers only make
//! the discriminator visible before the payload is buffered, so payload
//! decoders such as [`crate::types::InputMessageContent`] can still see the
//! original number representation on the JSON path.
//!
//! The common path streams the payload from the original deserializer. Scalar
//! prefixes of a late tag are replayed; a container-valued prefix is rebuilt
//! as raw JSON text (or as a duplicate-checked value for non-human-readable
//! inputs). This fallback does not define a second wire schema.
//!
//! Input that was already materialized into [`serde_json::Value`] cannot
//! recover distinctions which `serde_json` itself normalized, such as
//! arbitrary-precision marker objects.

use serde::{
    de::{self, DeserializeOwned, DeserializeSeed, MapAccess, Visitor},
    Deserialize, Deserializer,
};
use serde_json::{value::RawValue, Value};
use std::{
    collections::{HashSet, VecDeque},
    fmt,
    hash::{Hash, Hasher},
    marker::PhantomData,
};

use super::unique_json_value::UniqueJsonValue;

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
///
/// `forbidden` names fields that must not appear together with the selected
/// variant. It is empty for maps that only need duplicate detection.
pub(crate) struct UniqueKeyMap<'de, A> {
    map: A,
    seen: HashSet<Key<'de>>,
    forbidden: &'static [&'static str],
}

impl<'de, A> UniqueKeyMap<'de, A> {
    pub(crate) fn new(map: A, reserved: &[&'static str]) -> Self {
        Self::new_checked(map, reserved, &[])
    }

    pub(crate) fn new_checked(
        map: A,
        reserved: &[&'static str],
        forbidden: &'static [&'static str],
    ) -> Self {
        let mut seen = HashSet::with_capacity(reserved.len() + 8);
        seen.extend(reserved.iter().map(|key| Key::Borrowed(key)));
        Self { map, seen, forbidden }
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
        if self.forbidden.contains(&key.as_str()) {
            return Err(de::Error::custom(format!("conflicting discriminator field `{key}`")));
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
            UniqueJsonValue::deserialize(deserializer)
                .map(|UniqueJsonValue(value)| Self::Value(value))
        }
    }
}

/// An object rebuilt after its discriminator was not found in a streaming
/// position.
pub(crate) enum BufferedObject {
    Json(String),
    Value(Value),
}

impl BufferedObject {
    pub(crate) fn deserialize<T: DeserializeOwned>(self) -> serde_json::Result<T> {
        match self {
            Self::Json(text) => serde_json::from_str(&text),
            Self::Value(value) => serde_json::from_value(value),
        }
    }
}

/// The result of looking for a trailing tag.
pub(crate) enum BufferedTag<'de, A> {
    /// Every field before the tag is a scalar; replay them while the remaining
    /// fields continue streaming.
    Stream { tag: String, fields: BufferedMap<'de, A> },
    /// A container preceded the tag; the object was rebuilt as raw JSON text
    /// (or a duplicate-checked value for non-human-readable inputs).
    Rebuild { tag: String, object: BufferedObject },
}

fn build_object(fields: Vec<(String, RawOrValue)>) -> serde_json::Result<BufferedObject> {
    if fields.iter().all(|(_, value)| matches!(value, RawOrValue::Value(_))) {
        let mut object = serde_json::Map::new();
        for (key, value) in fields {
            let RawOrValue::Value(value) = value else { unreachable!("checked above") };
            object.insert(key, value);
        }
        return Ok(BufferedObject::Value(Value::Object(object)));
    }

    let capacity =
        2 + fields.iter().map(|(key, value)| key.len() + 3 + raw_field_len(value)).sum::<usize>();
    let mut text = Vec::with_capacity(capacity);
    text.push(b'{');
    for (index, (key, value)) in fields.into_iter().enumerate() {
        if index > 0 {
            text.push(b',');
        }
        serde_json::to_writer(&mut text, &key)?;
        text.push(b':');
        match value {
            RawOrValue::Json(raw) => text.extend_from_slice(raw.get().as_bytes()),
            RawOrValue::Value(value) => serde_json::to_writer(&mut text, &value)?,
        }
    }
    text.push(b'}');
    let text = String::from_utf8(text).map_err(|error| {
        serde_json::Error::io(std::io::Error::new(std::io::ErrorKind::InvalidData, error))
    })?;
    Ok(BufferedObject::Json(text))
}

fn raw_field_len(value: &RawOrValue) -> usize {
    match value {
        RawOrValue::Json(raw) => raw.get().len(),
        // Rebuilt values are scalar prefixes from a kind fallback; exact
        // length is not needed because the buffer can grow.
        RawOrValue::Value(_) => 16,
    }
}

/// Buffers the object until `tag` is found. Scalar prefixes are replayed;
/// a container-valued prefix is rebuilt as raw JSON text so numeric payloads
/// keep their wire representation.
pub(crate) fn buffer_until_tag<'de, A: MapAccess<'de>>(
    first_key: Key<'de>,
    mut map: A,
    tag: &'static str,
) -> Result<BufferedTag<'de, A>, A::Error> {
    let mut fields = Vec::with_capacity(8);
    let mut seen = HashSet::with_capacity(8);
    seen.insert(first_key.clone());
    let mut all_scalars = true;

    let value = map.next_value::<RawOrValue>()?;
    all_scalars &= raw_or_value_is_scalar(&value);
    fields.push((first_key, value));

    while let Some(key) = map.next_key::<Key<'de>>()? {
        if !seen.insert(key.clone()) {
            return Err(de::Error::custom("duplicate decoded JSON object key"));
        }
        let value = map.next_value::<RawOrValue>()?;
        if key.as_str() == tag {
            let tag_value = match value {
                RawOrValue::Json(raw) => {
                    serde_json::from_str::<String>(raw.get()).map_err(de::Error::custom)?
                }
                RawOrValue::Value(value) => {
                    serde_json::from_value::<String>(value).map_err(de::Error::custom)?
                }
            };
            while let Some(key) = map.next_key::<Key<'de>>()? {
                if !seen.insert(key.clone()) {
                    return Err(de::Error::custom("duplicate decoded JSON object key"));
                }
                let value = map.next_value::<RawOrValue>()?;
                all_scalars &= raw_or_value_is_scalar(&value);
                fields.push((key, value));
            }
            if all_scalars {
                let mut buffered = VecDeque::with_capacity(fields.len());
                for (key, value) in fields {
                    let value = raw_or_value_into_value(value).map_err(de::Error::custom)?;
                    buffered.push_back((key, value));
                }
                return Ok(BufferedTag::Stream {
                    tag: tag_value,
                    fields: BufferedMap::new(buffered, None, map),
                });
            }
            let fields = fields.into_iter().map(|(key, value)| (key.into_owned(), value)).collect();
            let object = build_object(fields).map_err(de::Error::custom)?;
            return Ok(BufferedTag::Rebuild { tag: tag_value, object });
        }
        all_scalars &= raw_or_value_is_scalar(&value);
        fields.push((key, value));
    }

    Err(de::Error::missing_field(tag))
}

fn raw_or_value_is_scalar(value: &RawOrValue) -> bool {
    match value {
        RawOrValue::Json(raw) => is_json_scalar(raw.get()),
        RawOrValue::Value(Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_)) => {
            true
        }
        RawOrValue::Value(Value::Array(_) | Value::Object(_)) => false,
    }
}

fn raw_or_value_into_value(value: RawOrValue) -> serde_json::Result<Value> {
    match value {
        RawOrValue::Json(raw) => serde_json::from_str(raw.get()),
        RawOrValue::Value(value) => Ok(value),
    }
}

/// The result of looking for the cached/non-cached field discriminator.
pub(crate) enum BufferedKind<'de, A> {
    /// No JSON container preceded the discriminator; buffered fields are
    /// replayed as owned values before the original map continues.
    Stream { key: Key<'de>, fields: BufferedMap<'de, A> },
    /// A JSON container preceded the discriminator; the object was rebuilt.
    Rebuild { key: String, object: BufferedObject },
}

/// Map access that replays captured scalar fields and then delegates the rest
/// of the object to the original map.
pub(crate) struct BufferedMap<'de, A> {
    buffered: VecDeque<(Key<'de>, Value)>,
    pending_key: Option<Key<'de>>,
    pending_value: Option<Value>,
    forbidden: &'static [&'static str],
    map: A,
}

impl<'de, A> BufferedMap<'de, A> {
    fn new(buffered: VecDeque<(Key<'de>, Value)>, pending_key: Option<Key<'de>>, map: A) -> Self {
        Self { buffered, pending_key, pending_value: None, forbidden: &[], map }
    }

    pub(crate) fn set_forbidden(&mut self, forbidden: &'static [&'static str]) {
        self.forbidden = forbidden;
    }
}

impl<'de, A: MapAccess<'de>> MapAccess<'de> for BufferedMap<'de, A> {
    type Error = A::Error;

    fn next_key_seed<K>(&mut self, seed: K) -> Result<Option<K::Value>, Self::Error>
    where
        K: DeserializeSeed<'de>,
    {
        if let Some(key) = self.pending_key.take() {
            self.pending_value = None;
            self.check_forbidden(&key)?;
            return deserialize_key(seed, &key).map(Some);
        }

        if let Some((key, value)) = self.buffered.pop_front() {
            self.pending_value = Some(value);
            self.check_forbidden(&key)?;
            return deserialize_key(seed, &key).map(Some);
        }

        let Some(key) = self.map.next_key::<Key<'de>>()? else {
            return Ok(None);
        };
        self.check_forbidden(&key)?;
        deserialize_key(seed, &key).map(Some)
    }

    fn next_value_seed<V>(&mut self, seed: V) -> Result<V::Value, Self::Error>
    where
        V: DeserializeSeed<'de>,
    {
        match self.pending_value.take() {
            Some(value) => seed.deserialize(value).map_err(de::Error::custom),
            None => self.map.next_value_seed(seed),
        }
    }
}

impl<A> BufferedMap<'_, A> {
    fn check_forbidden<E: de::Error>(&self, key: &Key<'_>) -> Result<(), E> {
        if self.forbidden.contains(&key.as_str()) {
            return Err(de::Error::custom(format!("conflicting discriminator field `{key}`")));
        }
        Ok(())
    }
}

fn is_json_scalar(raw: &str) -> bool {
    matches!(
        raw.bytes().find(|byte| !byte.is_ascii_whitespace()),
        Some(b'"' | b'-' | b'0'..=b'9' | b't' | b'f' | b'n')
    )
}

/// Buffers fields until one of `keys` is found. Scalar prefixes stay eligible
/// for streaming; a container forces a rebuilt object.
pub(crate) fn buffer_until_any_key<'de, A: MapAccess<'de>>(
    first_key: Key<'de>,
    mut map: A,
    keys: &[&'static str],
) -> Result<BufferedKind<'de, A>, A::Error> {
    let mut buffered = VecDeque::with_capacity(8);
    let mut key = first_key;

    loop {
        if keys.contains(&key.as_str()) {
            return Ok(BufferedKind::Stream {
                key: key.clone(),
                fields: BufferedMap::new(buffered, Some(key), map),
            });
        }

        let value = map.next_value::<RawOrValue>()?;
        match value {
            RawOrValue::Json(raw) if is_json_scalar(raw.get()) => {
                let value = serde_json::from_str::<Value>(raw.get()).map_err(de::Error::custom)?;
                buffered.push_back((key, value));
            }
            RawOrValue::Value(value) => buffered.push_back((key, value)),
            RawOrValue::Json(raw) => {
                let mut fields = Vec::with_capacity(buffered.len() + 1);
                let mut seen = HashSet::with_capacity(buffered.len() + 9);
                for (key, value) in buffered.drain(..) {
                    if !seen.insert(key.clone()) {
                        return Err(de::Error::custom("duplicate decoded JSON object key"));
                    }
                    fields.push((key, RawOrValue::Value(value)));
                }
                if !seen.insert(key.clone()) {
                    return Err(de::Error::custom("duplicate decoded JSON object key"));
                }
                fields.push((key, RawOrValue::Json(raw)));
                return buffer_kind_rest(map, keys, fields, seen);
            }
        }

        let Some(next) = map.next_key::<Key<'de>>()? else {
            return Err(de::Error::custom("missing inline query result kind discriminator"));
        };
        key = next;
    }
}

fn buffer_kind_rest<'de, A: MapAccess<'de>>(
    mut map: A,
    keys: &[&'static str],
    mut fields: Vec<(Key<'de>, RawOrValue)>,
    mut seen: HashSet<Key<'de>>,
) -> Result<BufferedKind<'de, A>, A::Error> {
    while let Some(key) = map.next_key::<Key<'de>>()? {
        if !seen.insert(key.clone()) {
            return Err(de::Error::custom("duplicate decoded JSON object key"));
        }
        let value = map.next_value::<RawOrValue>()?;
        let found = keys.contains(&key.as_str());
        fields.push((key.clone(), value));

        if found {
            while let Some(key) = map.next_key::<Key<'de>>()? {
                if !seen.insert(key.clone()) {
                    return Err(de::Error::custom("duplicate decoded JSON object key"));
                }
                if keys.contains(&key.as_str()) {
                    return Err(de::Error::custom(format!(
                        "conflicting discriminator field `{key}`"
                    )));
                }
                let value = map.next_value::<RawOrValue>()?;
                fields.push((key, value));
            }
            let fields = fields.into_iter().map(|(key, value)| (key.into_owned(), value)).collect();
            let object = build_object(fields).map_err(de::Error::custom)?;
            return Ok(BufferedKind::Rebuild { key: key.into_owned(), object });
        }
    }

    Err(de::Error::custom("missing inline query result kind discriminator"))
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
