//! Private helpers for streaming tagged wire decoding.
//!
//! Public types keep their existing Serde attributes. These helpers only make
//! the discriminator visible before the payload is buffered, so payload
//! decoders such as [`crate::types::InputMessageContent`] can still see the
//! original number representation on the JSON path.
//!
//! The common path streams the payload from the original deserializer. Scalar
//! prefixes of a late tag are replayed; a container-valued prefix is rebuilt
//! (raw JSON text for the JSON-capable capture, a duplicate-checked generic
//! value for typed capture). This fallback does not define a second wire
//! schema. Typed capture reads schema-known fields with their concrete types
//! before buffering, so it stays format-generic: JSON `arbitrary_precision`
//! numbers and literal marker objects keep their distinct outcomes because
//! the numeric fields are never routed through a generic `any` capture.
//!
//! Input that was already materialized into [`serde_json::Value`] cannot
//! recover distinctions which `serde_json` itself normalized, such as
//! arbitrary-precision marker objects.

use serde::{
    de::{
        self, DeserializeOwned, DeserializeSeed, EnumAccess, MapAccess, SeqAccess, Unexpected,
        VariantAccess, Visitor,
    },
    Deserialize, Deserializer,
};
use serde_json::{value::RawValue, Value};
use std::{
    collections::{HashSet, VecDeque},
    fmt,
    hash::{Hash, Hasher},
    marker::PhantomData,
    vec,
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

/// A field value captured generically from any Serde format.
///
/// Used by typed capture for schema-unknown fields. Numbers arrive as
/// concrete integer/float visits on non-JSON formats; on the JSON path the
/// schema-known numeric fields are read typed instead (see
/// [`CaptureStrategy::TypedFields`]), so this capture never has to decide
/// whether an `arbitrary_precision` marker map is a genuine number.
#[derive(Clone, Debug)]
pub(crate) enum CapturedValue {
    Null,
    Bool(bool),
    I64(i64),
    U64(u64),
    F64(f64),
    I128(i128),
    U128(u128),
    String(String),
    /// A genuine `arbitrary_precision` number reconstructed from its wire
    /// lexeme. The lexeme is kept verbatim so typed replay parses it with
    /// the target type (`-0` stays negative zero for `f64`, `0` for ints).
    Number(String),
    Bytes(Vec<u8>),
    Seq(Vec<CapturedValue>),
    Map(Vec<(String, CapturedValue)>),
}

impl CapturedValue {
    fn is_scalar(&self) -> bool {
        matches!(
            self,
            Self::Null
                | Self::Bool(_)
                | Self::I64(_)
                | Self::U64(_)
                | Self::F64(_)
                | Self::I128(_)
                | Self::U128(_)
                | Self::String(_)
                | Self::Number(_)
        )
    }

    fn unexpected(&self) -> Unexpected<'_> {
        match self {
            Self::Null => Unexpected::Unit,
            Self::Bool(value) => Unexpected::Bool(*value),
            Self::I64(value) => Unexpected::Signed(*value),
            Self::U64(value) => Unexpected::Unsigned(*value),
            Self::F64(value) => Unexpected::Float(*value),
            Self::I128(_) => Unexpected::Other("i128"),
            Self::U128(_) => Unexpected::Other("u128"),
            Self::String(value) => Unexpected::Str(value),
            Self::Number(_) => Unexpected::Other("number"),
            Self::Bytes(value) => Unexpected::Bytes(value),
            Self::Seq(_) => Unexpected::Seq,
            Self::Map(_) => Unexpected::Map,
        }
    }
}

impl<'de> Deserialize<'de> for CapturedValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(CapturedVisitor)
    }
}

struct CapturedSeed;

impl<'de> DeserializeSeed<'de> for CapturedSeed {
    type Value = CapturedValue;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(CapturedVisitor)
    }
}

/// Records whether a map value arrived as an owned `String` visit.
///
/// With `arbitrary_precision`, serde_json presents a genuine number token
/// to generic visitors as a singleton marker map whose inner value comes
/// from an owned-string deserializer (`visit_string`), while the same
/// object written literally in JSON text arrives from the `from_str`/
/// `from_slice` stream parser (`visit_borrowed_str`/`visit_str`). That
/// observable difference is what lets generic capture reconstruct genuine
/// numbers without accepting literal marker objects on those entry points.
/// It is not a Serde contract: `from_reader` (owned reads) and `from_value`
/// present literal inner strings as owned too, so a literal marker object
/// in a generic-captured position is reconstructed as a number there.
/// Schema-known numeric fields do not depend on this: they are converted
/// from the captured value and a still-map capture fails their concrete
/// conversion on replay into the selected variant, while typed streaming
/// reads (type-first fast path, `InputMessageContent` numerics) reject
/// marker objects on every entry point.
struct MapValueVisitor<'a> {
    owned_string: &'a std::cell::Cell<bool>,
}

impl<'de> Visitor<'de> for MapValueVisitor<'_> {
    type Value = CapturedValue;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("any value")
    }

    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Self::Value, E> {
        CapturedVisitor.visit_bool(value)
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
        CapturedVisitor.visit_i64(value)
    }

    fn visit_i128<E: de::Error>(self, value: i128) -> Result<Self::Value, E> {
        CapturedVisitor.visit_i128(value)
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
        CapturedVisitor.visit_u64(value)
    }

    fn visit_u128<E: de::Error>(self, value: u128) -> Result<Self::Value, E> {
        CapturedVisitor.visit_u128(value)
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Self::Value, E> {
        CapturedVisitor.visit_f64(value)
    }

    fn visit_borrowed_str<E: de::Error>(self, value: &'de str) -> Result<Self::Value, E> {
        CapturedVisitor.visit_borrowed_str(value)
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        self.owned_string.set(true);
        CapturedVisitor.visit_str(value)
    }

    fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
        self.owned_string.set(true);
        CapturedVisitor.visit_string(value)
    }

    fn visit_bytes<E: de::Error>(self, value: &[u8]) -> Result<Self::Value, E> {
        CapturedVisitor.visit_bytes(value)
    }

    fn visit_byte_buf<E: de::Error>(self, value: Vec<u8>) -> Result<Self::Value, E> {
        CapturedVisitor.visit_byte_buf(value)
    }

    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        CapturedVisitor.visit_none()
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        CapturedVisitor.visit_unit()
    }

    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        CapturedVisitor.visit_some(deserializer)
    }

    fn visit_newtype_struct<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        CapturedVisitor.visit_newtype_struct(deserializer)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, sequence: A) -> Result<Self::Value, A::Error> {
        CapturedVisitor.visit_seq(sequence)
    }

    fn visit_map<A: MapAccess<'de>>(self, object: A) -> Result<Self::Value, A::Error> {
        CapturedVisitor.visit_map(object)
    }

    fn visit_enum<A: EnumAccess<'de>>(self, data: A) -> Result<Self::Value, A::Error> {
        CapturedVisitor.visit_enum(data)
    }
}

struct MapValueSeed<'a> {
    owned_string: &'a std::cell::Cell<bool>,
}

impl<'de> DeserializeSeed<'de> for MapValueSeed<'_> {
    type Value = CapturedValue;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(MapValueVisitor { owned_string: self.owned_string })
    }
}

struct CapturedVisitor;

impl<'de> Visitor<'de> for CapturedVisitor {
    type Value = CapturedValue;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("any value")
    }

    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Self::Value, E> {
        Ok(CapturedValue::Bool(value))
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
        Ok(CapturedValue::I64(value))
    }

    fn visit_i128<E: de::Error>(self, value: i128) -> Result<Self::Value, E> {
        Ok(CapturedValue::I128(value))
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
        Ok(CapturedValue::U64(value))
    }

    fn visit_u128<E: de::Error>(self, value: u128) -> Result<Self::Value, E> {
        Ok(CapturedValue::U128(value))
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Self::Value, E> {
        Ok(CapturedValue::F64(value))
    }

    fn visit_borrowed_str<E: de::Error>(self, value: &'de str) -> Result<Self::Value, E> {
        Ok(CapturedValue::String(value.to_owned()))
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        Ok(CapturedValue::String(value.to_owned()))
    }

    fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
        Ok(CapturedValue::String(value))
    }

    fn visit_bytes<E: de::Error>(self, value: &[u8]) -> Result<Self::Value, E> {
        Ok(CapturedValue::Bytes(value.to_owned()))
    }

    fn visit_byte_buf<E: de::Error>(self, value: Vec<u8>) -> Result<Self::Value, E> {
        Ok(CapturedValue::Bytes(value))
    }

    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(CapturedValue::Null)
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(CapturedValue::Null)
    }

    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        CapturedValue::deserialize(deserializer)
    }

    fn visit_newtype_struct<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        CapturedValue::deserialize(deserializer)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<Self::Value, A::Error> {
        let mut values = Vec::with_capacity(sequence.size_hint().unwrap_or(0));
        while let Some(value) = sequence.next_element_seed(CapturedSeed)? {
            values.push(value);
        }
        Ok(CapturedValue::Seq(values))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut object: A) -> Result<Self::Value, A::Error> {
        let mut values = Vec::with_capacity(object.size_hint().unwrap_or(0));
        let mut seen = HashSet::new();
        let flavor = std::cell::Cell::new(false);
        let mut owned_string = false;
        while let Some(key) = object.next_key::<Key<'de>>()? {
            if !seen.insert(key.as_str().to_owned()) {
                return Err(de::Error::custom("duplicate decoded JSON object key"));
            }
            let value = object.next_value_seed(MapValueSeed { owned_string: &flavor })?;
            // Only the first entry's flavor is meaningful for the singleton
            // reconstruction check below; later entries keep plain capture.
            if values.is_empty() {
                owned_string = flavor.get();
            }
            values.push((key.into_owned(), value));
        }
        // With `arbitrary_precision`, serde_json presents a genuine number
        // token to generic visitors as a singleton marker map, while the
        // same object written literally in JSON text is a plain map; the
        // two differ in how the inner value is visited (see
        // `MapValueVisitor`). Delegate reconstruction to serde_json (which
        // owns the marker spelling) only for the genuine shape, so genuine
        // numbers survive generic capture and literal marker objects stay
        // maps that numeric fields reject on replay. Schema-known numeric
        // fields are read typed instead (see `capture_typed`) regardless.
        if values.len() == 1 && owned_string {
            let map_value = captured_to_value(CapturedValue::Map(values));
            if let Ok(number) = serde_json::Number::deserialize(&map_value) {
                return Ok(CapturedValue::Number(number.to_string()));
            }
            return Ok(captured_from_value(map_value));
        }
        Ok(CapturedValue::Map(values))
    }

    fn visit_enum<A: EnumAccess<'de>>(self, data: A) -> Result<Self::Value, A::Error> {
        // Only unit variants are captured (as their name), mirroring serde's
        // own content buffering, which rejects wider enum input.
        let (variant, access) = data.variant::<String>()?;
        access.unit_variant()?;
        Ok(CapturedValue::String(variant))
    }
}

/// [`Deserializer`] over a captured value, carrying the caller's error type
/// so replay failures surface in the enclosing format's error type.
pub(crate) struct CapturedDeserializer<E>(CapturedValue, PhantomData<E>);

// Reconstructed lexemes are parsed with the exact target type
// (`deserialize_any` below delegates to serde_json's number deserializer):
// `-0` stays negative zero for `f64` and an ordinary `0` for integers, and
// integers never round-trip through `f64`.
macro_rules! deserialize_number {
    ($name:ident, $visit:ident, $ty:ty) => {
        fn $name<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, E> {
            match self.0 {
                CapturedValue::Number(ref lexeme) => {
                    let value: $ty = serde_json::from_str(lexeme)
                        .map_err(|error| E::custom(error.to_string()))?;
                    visitor.$visit(value)
                }
                other => CapturedDeserializer(other, PhantomData).deserialize_any(visitor),
            }
        }
    };
}

impl<'de, E: de::Error> Deserializer<'de> for CapturedDeserializer<E> {
    type Error = E;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, E> {
        match self.0 {
            CapturedValue::Null => visitor.visit_unit(),
            CapturedValue::Bool(value) => visitor.visit_bool(value),
            CapturedValue::I64(value) => visitor.visit_i64(value),
            CapturedValue::U64(value) => visitor.visit_u64(value),
            CapturedValue::F64(value) => visitor.visit_f64(value),
            CapturedValue::I128(value) => visitor.visit_i128(value),
            CapturedValue::U128(value) => visitor.visit_u128(value),
            CapturedValue::String(value) => visitor.visit_string(value),
            CapturedValue::Number(lexeme) => {
                // Delegate to serde_json's own number deserializer (error
                // mapped into the caller's error type): it owns the lexeme
                // semantics, including which conversions overflow.
                let number: serde_json::Number = lexeme.parse().map_err(E::custom)?;
                number.deserialize_any(visitor).map_err(|error| E::custom(error.to_string()))
            }
            CapturedValue::Bytes(value) => visitor.visit_byte_buf(value),
            CapturedValue::Seq(values) => visitor
                .visit_seq(CapturedSeqAccess { iter: values.into_iter(), error: PhantomData }),
            CapturedValue::Map(values) => visitor.visit_map(CapturedMapAccess {
                iter: values.into_iter(),
                value: None,
                error: PhantomData,
            }),
        }
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, E> {
        match self.0 {
            CapturedValue::Null => visitor.visit_none(),
            value => visitor.visit_some(CapturedDeserializer(value, PhantomData)),
        }
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, E> {
        match self.0 {
            CapturedValue::String(variant) => {
                visitor.visit_enum(CapturedEnumAccess { variant, value: None, error: PhantomData })
            }
            CapturedValue::Map(mut entries) if entries.len() == 1 => {
                let (variant, value) = entries.pop().expect("checked length");
                visitor.visit_enum(CapturedEnumAccess {
                    variant,
                    value: Some(value),
                    error: PhantomData,
                })
            }
            other => Err(E::invalid_type(other.unexpected(), &"enum")),
        }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, E> {
        visitor.visit_newtype_struct(self)
    }

    fn is_human_readable(&self) -> bool {
        false
    }

    deserialize_number!(deserialize_i8, visit_i8, i8);
    deserialize_number!(deserialize_i16, visit_i16, i16);
    deserialize_number!(deserialize_i32, visit_i32, i32);
    deserialize_number!(deserialize_i64, visit_i64, i64);
    deserialize_number!(deserialize_i128, visit_i128, i128);
    deserialize_number!(deserialize_u8, visit_u8, u8);
    deserialize_number!(deserialize_u16, visit_u16, u16);
    deserialize_number!(deserialize_u32, visit_u32, u32);
    deserialize_number!(deserialize_u64, visit_u64, u64);
    deserialize_number!(deserialize_u128, visit_u128, u128);
    deserialize_number!(deserialize_f32, visit_f32, f32);
    deserialize_number!(deserialize_f64, visit_f64, f64);

    serde::forward_to_deserialize_any! {
        bool char str string
        bytes byte_buf unit unit_struct seq tuple tuple_struct map struct
        identifier ignored_any
    }
}

struct CapturedSeqAccess<E> {
    iter: vec::IntoIter<CapturedValue>,
    error: PhantomData<E>,
}

impl<'de, E: de::Error> SeqAccess<'de> for CapturedSeqAccess<E> {
    type Error = E;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, E> {
        match self.iter.next() {
            Some(value) => seed.deserialize(CapturedDeserializer(value, PhantomData)).map(Some),
            None => Ok(None),
        }
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.iter.len())
    }
}

struct CapturedMapAccess<E> {
    iter: vec::IntoIter<(String, CapturedValue)>,
    value: Option<CapturedValue>,
    error: PhantomData<E>,
}

impl<'de, E: de::Error> MapAccess<'de> for CapturedMapAccess<E> {
    type Error = E;

    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, E> {
        match self.iter.next() {
            Some((key, value)) => {
                self.value = Some(value);
                seed.deserialize(de::value::StringDeserializer::<E>::new(key)).map(Some)
            }
            None => Ok(None),
        }
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, E> {
        match self.value.take() {
            Some(value) => seed.deserialize(CapturedDeserializer(value, PhantomData)),
            None => Err(E::custom("value captured without a key")),
        }
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.iter.len())
    }
}

struct CapturedEnumAccess<E> {
    variant: String,
    value: Option<CapturedValue>,
    error: PhantomData<E>,
}

impl<'de, E: de::Error> EnumAccess<'de> for CapturedEnumAccess<E> {
    type Error = E;
    type Variant = CapturedVariantAccess<E>;

    fn variant_seed<V: DeserializeSeed<'de>>(
        self,
        seed: V,
    ) -> Result<(V::Value, Self::Variant), E> {
        let value = seed.deserialize(de::value::StringDeserializer::<E>::new(self.variant))?;
        Ok((value, CapturedVariantAccess { value: self.value, error: PhantomData }))
    }
}

struct CapturedVariantAccess<E> {
    value: Option<CapturedValue>,
    error: PhantomData<E>,
}

impl<'de, E: de::Error> VariantAccess<'de> for CapturedVariantAccess<E> {
    type Error = E;

    fn unit_variant(self) -> Result<(), E> {
        match self.value {
            None => Ok(()),
            Some(value) => Err(E::invalid_type(value.unexpected(), &"unit variant")),
        }
    }

    fn newtype_variant<T: Deserialize<'de>>(self) -> Result<T, E> {
        match self.value {
            Some(value) => T::deserialize(CapturedDeserializer(value, PhantomData)),
            None => Err(E::custom("expected newtype variant")),
        }
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, E> {
        match self.value {
            Some(value) => seed.deserialize(CapturedDeserializer(value, PhantomData)),
            None => Err(E::custom("expected newtype variant")),
        }
    }

    fn tuple_variant<V: Visitor<'de>>(self, _len: usize, visitor: V) -> Result<V::Value, E> {
        match self.value {
            Some(CapturedValue::Seq(values)) => visitor
                .visit_seq(CapturedSeqAccess { iter: values.into_iter(), error: PhantomData }),
            other => Err(E::invalid_type(
                other.as_ref().map_or(Unexpected::Unit, |value| value.unexpected()),
                &"tuple variant",
            )),
        }
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, E> {
        match self.value {
            Some(CapturedValue::Map(values)) => visitor.visit_map(CapturedMapAccess {
                iter: values.into_iter(),
                value: None,
                error: PhantomData,
            }),
            other => Err(E::invalid_type(
                other.as_ref().map_or(Unexpected::Unit, |value| value.unexpected()),
                &"struct variant",
            )),
        }
    }
}

fn captured_from_value(value: Value) -> CapturedValue {
    match value {
        Value::Null => CapturedValue::Null,
        Value::Bool(value) => CapturedValue::Bool(value),
        Value::Number(number) => CapturedValue::Number(number.to_string()),
        Value::String(value) => CapturedValue::String(value),
        Value::Array(values) => {
            CapturedValue::Seq(values.into_iter().map(captured_from_value).collect())
        }
        Value::Object(values) => CapturedValue::Map(
            values.into_iter().map(|(key, value)| (key, captured_from_value(value))).collect(),
        ),
    }
}

fn captured_to_value(value: CapturedValue) -> Value {
    match value {
        CapturedValue::Null => Value::Null,
        CapturedValue::Bool(value) => Value::Bool(value),
        CapturedValue::I64(value) => Value::Number(value.into()),
        CapturedValue::U64(value) => Value::Number(value.into()),
        CapturedValue::F64(value) => {
            serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
        }
        CapturedValue::I128(value) => i64::try_from(value)
            .map_or_else(|_| Value::String(value.to_string()), |value| Value::Number(value.into())),
        CapturedValue::U128(value) => u64::try_from(value)
            .map_or_else(|_| Value::String(value.to_string()), |value| Value::Number(value.into())),
        CapturedValue::String(value) => Value::String(value),
        CapturedValue::Number(lexeme) => {
            lexeme.parse().unwrap_or_else(|_| serde_json::Number::from(0).into())
        }
        CapturedValue::Bytes(values) => {
            Value::Array(values.into_iter().map(|value| Value::Number(value.into())).collect())
        }
        CapturedValue::Seq(values) => {
            Value::Array(values.into_iter().map(captured_to_value).collect())
        }
        CapturedValue::Map(values) => Value::Object(
            values.into_iter().map(|(key, value)| (key, captured_to_value(value))).collect(),
        ),
    }
}

/// How deeply a schema-known wire field is read before buffering.
#[derive(Clone, Copy)]
pub(crate) enum FieldKind {
    /// Read as `Option<String>`; explicit `null` stays `None`.
    Str,
    /// Read as a required `f64` (coordinates that are required in every
    /// DTO defining them; explicit `null` is an error, as on replay).
    F64,
    /// Read as `Option<f64>`.
    F64Optional,
    /// Read as `Option<u32>` (also covers the `u16`/`Seconds`/`LivePeriod`
    /// representations, which deserialize from `u32`).
    U32,
    /// Read as `Option<bool>`.
    Bool,
    /// Read as `Option<InputMessageContent>` through its own streaming
    /// visitor, then stored as a captured value.
    Content,
    /// Read as `Option<Vec<MessageEntity>>`, then stored captured.
    Entities,
}

/// How fields are captured while a discriminator is still unknown.
#[derive(Clone, Copy)]
pub(crate) enum CaptureStrategy {
    /// JSON-specific raw capture for human-readable input, duplicate-checked
    /// generic value otherwise (the Rich wire path).
    RawOrValue,
    /// Schema-known fields are read typed by name; everything else is
    /// captured generically. Format-generic: no JSON assumption.
    TypedFields(&'static [(&'static str, FieldKind)]),
}

/// A buffered field value under either capture strategy.
enum StoredValue {
    Raw(RawOrValue),
    Value(Value),
    Captured(CapturedValue),
}

impl StoredValue {
    fn is_scalar(&self) -> bool {
        match self {
            Self::Raw(raw) => raw_or_value_is_scalar(raw),
            Self::Value(Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_)) => true,
            Self::Value(Value::Array(_) | Value::Object(_)) => false,
            Self::Captured(value) => value.is_scalar(),
        }
    }
}

fn captured_as_f64(value: &CapturedValue) -> Option<f64> {
    match value {
        // Under `arbitrary_precision`, a `-0` token reaches generic capture
        // as `visit_i64(0)` while `0` arrives as `visit_u64(0)`; the signed
        // zero therefore unambiguously denotes negative zero here.
        CapturedValue::I64(0) => Some(-0.0),
        CapturedValue::I64(value) => Some(*value as f64),
        CapturedValue::U64(value) => Some(*value as f64),
        CapturedValue::F64(value) => Some(*value),
        CapturedValue::I128(value) => Some(*value as f64),
        CapturedValue::U128(value) => Some(*value as f64),
        _ => None,
    }
}

fn captured_as_u32(value: &CapturedValue) -> Option<u32> {
    match value {
        CapturedValue::I64(value) => u32::try_from(*value).ok(),
        CapturedValue::U64(value) => u32::try_from(*value).ok(),
        CapturedValue::I128(value) => u32::try_from(*value).ok(),
        CapturedValue::U128(value) => u32::try_from(*value).ok(),
        _ => None,
    }
}

/// Captures a schema-known field before the variant is selected.
///
/// The value is captured generically first and only then converted to the
/// known type. A failed conversion keeps the generic capture, so replay
/// into the selected variant decides: a field that does not belong to the
/// variant stays ignored (as the released decoder had it), while a field
/// that does belong still fails with its concrete type error. Typed
/// streaming reads on the type-first path are unaffected.
fn capture_typed<'de, A: MapAccess<'de>>(
    map: &mut A,
    kind: FieldKind,
) -> Result<CapturedValue, A::Error> {
    let captured = map.next_value::<CapturedValue>()?;
    Ok(match kind {
        FieldKind::Str | FieldKind::Bool => captured,
        FieldKind::F64 | FieldKind::F64Optional => match captured_as_f64(&captured) {
            Some(value) => CapturedValue::F64(value),
            None => captured,
        },
        FieldKind::U32 => match captured_as_u32(&captured) {
            Some(value) => CapturedValue::U64(u64::from(value)),
            None => captured,
        },
        FieldKind::Content => {
            match crate::types::InputMessageContent::deserialize(CapturedDeserializer::<A::Error>(
                captured.clone(),
                PhantomData,
            )) {
                Ok(value) => match serde_json::to_value(value) {
                    Ok(value) => captured_from_value(value),
                    Err(_) => captured,
                },
                Err(_) => captured,
            }
        }
        FieldKind::Entities => {
            match Vec::<crate::types::MessageEntity>::deserialize(CapturedDeserializer::<A::Error>(
                captured.clone(),
                PhantomData,
            )) {
                Ok(value) => match serde_json::to_value(value) {
                    Ok(value) => captured_from_value(value),
                    Err(_) => captured,
                },
                Err(_) => captured,
            }
        }
    })
}

fn capture_field<'de, A: MapAccess<'de>>(
    map: &mut A,
    key: &Key<'de>,
    strategy: CaptureStrategy,
) -> Result<StoredValue, A::Error> {
    match strategy {
        CaptureStrategy::RawOrValue => Ok(StoredValue::Raw(map.next_value::<RawOrValue>()?)),
        CaptureStrategy::TypedFields(table) => {
            match table.iter().find(|(name, _)| *name == key.as_str()) {
                Some((_, kind)) => capture_typed(map, *kind).map(StoredValue::Captured),
                None => map.next_value::<CapturedValue>().map(StoredValue::Captured),
            }
        }
    }
}

/// An object rebuilt after its discriminator was not found in a streaming
/// position.
pub(crate) enum BufferedObject {
    Json(String),
    Value(Value),
    Captured(CapturedValue),
}

impl BufferedObject {
    pub(crate) fn deserialize<T: DeserializeOwned>(self) -> serde_json::Result<T> {
        match self {
            Self::Json(text) => serde_json::from_str(&text),
            Self::Value(value) => serde_json::from_value(value),
            Self::Captured(value) => T::deserialize(CapturedDeserializer(value, PhantomData)),
        }
    }
}

/// The result of looking for a trailing tag.
pub(crate) enum BufferedTag<'de, A> {
    /// Every field before the tag is a scalar; replay them while the remaining
    /// fields continue streaming.
    Stream { tag: String, fields: BufferedMap<'de, A> },
    /// A container preceded the tag; the object was rebuilt for replay.
    Rebuild { tag: String, object: BufferedObject },
}

fn build_object(fields: Vec<(String, StoredValue)>) -> serde_json::Result<BufferedObject> {
    if fields.iter().all(|(_, value)| matches!(value, StoredValue::Captured(_))) {
        let fields = fields
            .into_iter()
            .map(|(key, value)| match value {
                StoredValue::Captured(value) => (key, value),
                _ => unreachable!("checked above"),
            })
            .collect();
        return Ok(BufferedObject::Captured(CapturedValue::Map(fields)));
    }

    if fields.iter().all(|(_, value)| matches!(value, StoredValue::Raw(RawOrValue::Value(_)))) {
        let mut object = serde_json::Map::new();
        for (key, value) in fields {
            let StoredValue::Raw(RawOrValue::Value(value)) = value else {
                unreachable!("checked above")
            };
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
            StoredValue::Raw(RawOrValue::Json(raw)) => text.extend_from_slice(raw.get().as_bytes()),
            StoredValue::Raw(RawOrValue::Value(value)) => serde_json::to_writer(&mut text, &value)?,
            StoredValue::Value(value) => serde_json::to_writer(&mut text, &value)?,
            StoredValue::Captured(value) => {
                serde_json::to_writer(&mut text, &captured_to_value(value))?
            }
        }
    }
    text.push(b'}');
    let text = String::from_utf8(text).map_err(|error| {
        serde_json::Error::io(std::io::Error::new(std::io::ErrorKind::InvalidData, error))
    })?;
    Ok(BufferedObject::Json(text))
}

fn raw_field_len(value: &StoredValue) -> usize {
    match value {
        StoredValue::Raw(RawOrValue::Json(raw)) => raw.get().len(),
        // Rebuilt values are scalar prefixes from a kind fallback; exact
        // length is not needed because the buffer can grow.
        StoredValue::Raw(RawOrValue::Value(_)) | StoredValue::Value(_) => 16,
        StoredValue::Captured(_) => 16,
    }
}

/// Buffers the object until `tag` is found. Scalar prefixes are replayed;
/// a container-valued prefix is rebuilt for replay.
pub(crate) fn buffer_until_tag<'de, A: MapAccess<'de>>(
    first_key: Key<'de>,
    mut map: A,
    tag: &'static str,
    strategy: CaptureStrategy,
) -> Result<BufferedTag<'de, A>, A::Error> {
    let mut fields = Vec::with_capacity(8);
    let mut seen = HashSet::with_capacity(8);
    seen.insert(first_key.clone());
    let mut all_scalars = true;

    let value = capture_field(&mut map, &first_key, strategy)?;
    all_scalars &= value.is_scalar();
    fields.push((first_key, value));

    while let Some(key) = map.next_key::<Key<'de>>()? {
        if !seen.insert(key.clone()) {
            return Err(de::Error::custom("duplicate decoded JSON object key"));
        }
        let value = capture_field(&mut map, &key, strategy)?;
        if key.as_str() == tag {
            let tag_value = match value {
                StoredValue::Raw(RawOrValue::Json(raw)) => {
                    serde_json::from_str::<String>(raw.get()).map_err(de::Error::custom)?
                }
                StoredValue::Raw(RawOrValue::Value(value)) => {
                    serde_json::from_value::<String>(value).map_err(de::Error::custom)?
                }
                StoredValue::Captured(CapturedValue::String(tag)) => tag,
                StoredValue::Captured(other) => {
                    return Err(de::Error::invalid_type(other.unexpected(), &"a string tag"));
                }
                StoredValue::Value(_) => {
                    return Err(de::Error::custom("value captured without a key"));
                }
            };
            while let Some(key) = map.next_key::<Key<'de>>()? {
                if !seen.insert(key.clone()) {
                    return Err(de::Error::custom("duplicate decoded JSON object key"));
                }
                let value = capture_field(&mut map, &key, strategy)?;
                all_scalars &= value.is_scalar();
                fields.push((key, value));
            }
            if all_scalars {
                let mut buffered = VecDeque::with_capacity(fields.len());
                for (key, value) in fields {
                    let value = match value {
                        StoredValue::Raw(raw) => StoredValue::Value(
                            raw_or_value_into_value(raw).map_err(de::Error::custom)?,
                        ),
                        other => other,
                    };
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
        all_scalars &= value.is_scalar();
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
    buffered: VecDeque<(Key<'de>, StoredValue)>,
    pending_key: Option<Key<'de>>,
    pending_value: Option<StoredValue>,
    forbidden: &'static [&'static str],
    map: A,
}

impl<'de, A> BufferedMap<'de, A> {
    fn new(
        buffered: VecDeque<(Key<'de>, StoredValue)>,
        pending_key: Option<Key<'de>>,
        map: A,
    ) -> Self {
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
            Some(StoredValue::Value(value)) => seed.deserialize(value).map_err(de::Error::custom),
            Some(StoredValue::Captured(value)) => {
                seed.deserialize(CapturedDeserializer(value, PhantomData))
            }
            Some(StoredValue::Raw(_)) => Err(de::Error::custom("raw field was not converted")),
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
    strategy: CaptureStrategy,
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

        let value = capture_field(&mut map, &key, strategy)?;
        if value.is_scalar() {
            let value = match value {
                StoredValue::Raw(raw) => {
                    StoredValue::Value(raw_or_value_into_value(raw).map_err(de::Error::custom)?)
                }
                other => other,
            };
            buffered.push_back((key, value));
        } else {
            let mut fields = Vec::with_capacity(buffered.len() + 1);
            let mut seen = HashSet::with_capacity(buffered.len() + 9);
            for (key, value) in buffered.drain(..) {
                if !seen.insert(key.clone()) {
                    return Err(de::Error::custom("duplicate decoded JSON object key"));
                }
                let value = match value {
                    StoredValue::Value(value) => StoredValue::Raw(RawOrValue::Value(value)),
                    other => other,
                };
                fields.push((key, value));
            }
            if !seen.insert(key.clone()) {
                return Err(de::Error::custom("duplicate decoded JSON object key"));
            }
            fields.push((key, value));
            return buffer_kind_rest(map, keys, fields, seen, strategy);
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
    mut fields: Vec<(Key<'de>, StoredValue)>,
    mut seen: HashSet<Key<'de>>,
    strategy: CaptureStrategy,
) -> Result<BufferedKind<'de, A>, A::Error> {
    while let Some(key) = map.next_key::<Key<'de>>()? {
        if !seen.insert(key.clone()) {
            return Err(de::Error::custom("duplicate decoded JSON object key"));
        }
        let value = capture_field(&mut map, &key, strategy)?;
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
                let value = capture_field(&mut map, &key, strategy)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde::de::DeserializeOwned;

    fn replay<T: DeserializeOwned>(lexeme: &str) -> Result<T, serde_json::Error> {
        T::deserialize(CapturedDeserializer::<serde_json::Error>(
            CapturedValue::Number(lexeme.to_owned()),
            PhantomData,
        ))
    }

    #[test]
    fn lexeme_replay_preserves_sign_of_float_targets() {
        for lexeme in ["-0", "-0.0", "-0e0"] {
            let value: f64 = replay(lexeme).unwrap();
            assert_eq!(value.to_bits(), (-0.0_f64).to_bits(), "{lexeme}");
        }
        for lexeme in ["0", "0.0"] {
            let value: f64 = replay(lexeme).unwrap();
            assert_eq!(value.to_bits(), 0.0_f64.to_bits(), "{lexeme}");
        }
    }

    #[test]
    fn lexeme_replay_is_exact_for_integer_targets() {
        // 2^53 + 1 must not round-trip through f64.
        assert_eq!(replay::<i64>("9007199254740993").unwrap(), 9_007_199_254_740_993);
        assert_eq!(replay::<u64>("9007199254740993").unwrap(), 9_007_199_254_740_993);
        assert_eq!(replay::<u64>("18446744073709551615").unwrap(), u64::MAX);
        assert!(replay::<i64>("18446744073709551615").is_err());
        assert_eq!(replay::<i64>("-9223372036854775808").unwrap(), i64::MIN);
        assert_eq!(replay::<u128>("340282366920938463463374607431768211455").unwrap(), u128::MAX);
        assert_eq!(replay::<i128>("-170141183460469231731687303715884105728").unwrap(), i128::MIN);
    }

    #[test]
    fn lexeme_replay_overflow_follows_serde_json_stream_semantics() {
        // `1e400` is rejected for float and integer targets alike, matching
        // serde_json's streaming number parser in both dispatch orders at
        // the DTO level; it never silently becomes infinity or an f64-folded
        // integer through generic capture.
        assert!(replay::<f64>("1e400").is_err());
        assert!(replay::<i64>("1e400").is_err());
        assert!(replay::<u32>("1e400").is_err());
        // serde_json's streaming integer parse rejects `-0` (it visits a
        // float), and replay follows the same semantics.
        assert!(replay::<i64>("-0").is_err());
    }
}
