use std::sync::{Arc, Mutex};

use crate::serde_multipart::{error::Error, multipart_policy::empty_json_object};

use reqwest::multipart::{Form, Part};
use serde::{
    ser::{Impossible, SerializeMap, SerializeSeq, SerializeStruct},
    Serialize, Serializer,
};

/// Records `attach://` references with generated-id shape (32 lowercase
/// hex chars — the `InputFile` id format) found in serialized JSON
/// buffers, for the attach/part correspondence check (audit B4-D04).
/// User text that happens to contain `attach://` followed by 32 hex
/// chars is indistinguishable from a generated reference; generated ids
/// are UUIDv4-simple, so collisions in practice are negligible.
pub(super) fn record_attach_ids(buf: &[u8], recorder: &Mutex<Vec<String>>) {
    const NEEDLE: &[u8] = b"attach://";
    let mut i = 0;
    while i + NEEDLE.len() + 32 <= buf.len() {
        if &buf[i..i + NEEDLE.len()] == NEEDLE {
            let suffix = &buf[i + NEEDLE.len()..i + NEEDLE.len() + 32];
            if suffix.iter().all(|b| b.is_ascii_hexdigit()) {
                recorder.lock().unwrap().push(String::from_utf8_lossy(suffix).into_owned());
                i += NEEDLE.len() + 32;
                continue;
            }
        }
        i += 1;
    }
}

pub(super) fn attach_id_of(v: &str) -> Option<String> {
    let suffix = v.strip_prefix("attach://")?;
    if suffix.len() == 32 && suffix.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(suffix.to_owned())
    } else {
        None
    }
}

pub(super) type AttachRecorder = Arc<Mutex<Vec<String>>>;

/// The main serializer that serializes top-level and structures
pub(super) struct MultipartSerializer {
    form: Form,
    recorder: AttachRecorder,
}

/// Serializer for maps (support for `#[serde(flatten)]`)
pub(super) struct MultipartMapSerializer {
    form: Form,
    key: Option<String>,
    recorder: AttachRecorder,
}

/// Serializer for single "fields" that are serialized as multipart "part"s.
///
/// - Integers serialized as their text decimal representation
/// - Strings and byte slices are serialized as-is, without any changes
/// - Structs are serialized with JSON
/// - C-like enums are serialized as their names
struct PartSerializer {
    recorder: AttachRecorder,
}

/// Struct or Seq -> Json -> Part serializer
struct JsonPartSerializer {
    recorder: AttachRecorder,
    // Values are appended directly into this buffer with
    // `serde_json::to_writer`, avoiding a per-field intermediate `String`
    // that is then copied into the growing output.
    buf: Vec<u8>,
    state: PartSerializerStructState,
}

/// State for `PartSerializerStruct`
///
/// Json doesn't allow trailing commas, so we need to know if we already
/// serialized something and need to add a comma before next field
enum PartSerializerStructState {
    Empty,
    Rest,
}

impl MultipartSerializer {
    #[allow(dead_code)]
    pub(super) fn new() -> Self {
        Self::new_with_recorder(Arc::new(Mutex::new(Vec::new())))
    }

    pub(super) fn new_with_recorder(recorder: AttachRecorder) -> Self {
        Self { form: Form::new(), recorder }
    }
}

impl Serializer for MultipartSerializer {
    type Ok = Form;
    type Error = Error;

    // for `serde(flatten)` (e.g.: in CreateNewStickerSet)
    type SerializeMap = MultipartMapSerializer;

    // The main serializer - struct
    type SerializeStruct = Self;

    // Unimplemented
    type SerializeSeq = Impossible<Self::Ok, Self::Error>;
    type SerializeTuple = Impossible<Self::Ok, Self::Error>;
    type SerializeTupleStruct = Impossible<Self::Ok, Self::Error>;
    type SerializeTupleVariant = Impossible<Self::Ok, Self::Error>;
    type SerializeStructVariant = Impossible<Self::Ok, Self::Error>;

    fn serialize_map(self, _: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        Ok(MultipartMapSerializer { form: Form::new(), key: None, recorder: self.recorder.clone() })
    }

    fn serialize_struct(
        self,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        Ok(self)
    }

    // Everything down below in this impl just returns
    // `Err(Error::TopLevelNotStruct)`

    fn serialize_bool(self, _: bool) -> Result<Self::Ok, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_i8(self, _: i8) -> Result<Self::Ok, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_i16(self, _: i16) -> Result<Self::Ok, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_i32(self, _: i32) -> Result<Self::Ok, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_i64(self, _: i64) -> Result<Self::Ok, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_u8(self, _: u8) -> Result<Self::Ok, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_u16(self, _: u16) -> Result<Self::Ok, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_u32(self, _: u32) -> Result<Self::Ok, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_u64(self, _: u64) -> Result<Self::Ok, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_f32(self, _: f32) -> Result<Self::Ok, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_f64(self, _: f64) -> Result<Self::Ok, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_char(self, _: char) -> Result<Self::Ok, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_str(self, _: &str) -> Result<Self::Ok, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_bytes(self, _: &[u8]) -> Result<Self::Ok, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_none(self) -> Result<Self::Ok, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_some<T: ?Sized>(self, _: &T) -> Result<Self::Ok, Self::Error>
    where
        T: Serialize,
    {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_unit_struct(self, _: &'static str) -> Result<Self::Ok, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_unit_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
    ) -> Result<Self::Ok, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_newtype_struct<T: ?Sized>(
        self,
        _: &'static str,
        _: &T,
    ) -> Result<Self::Ok, Self::Error>
    where
        T: Serialize,
    {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_newtype_variant<T: ?Sized>(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: &T,
    ) -> Result<Self::Ok, Self::Error>
    where
        T: Serialize,
    {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_seq(self, _: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_tuple(self, _: usize) -> Result<Self::SerializeTuple, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_tuple_struct(
        self,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleStruct, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleVariant, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }

    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        Err(Error::TopLevelNotStruct)
    }
}

impl SerializeStruct for MultipartSerializer {
    type Ok = Form;
    type Error = Error;

    fn serialize_field<T: ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error>
    where
        T: Serialize,
    {
        let part = value.serialize(PartSerializer { recorder: self.recorder.clone() })?;
        take_mut::take(&mut self.form, |f| f.part(key, part));

        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok(self.form)
    }
}

impl SerializeMap for MultipartMapSerializer {
    type Ok = Form;
    type Error = Error;

    fn serialize_key<T: ?Sized>(&mut self, key: &T) -> Result<(), Self::Error>
    where
        T: Serialize,
    {
        if self.key.is_some() {
            return Err(Error::UnsupportedShape("map key serialized before previous key's value"));
        }

        // Propagate serialization failures and reject non-string keys
        // instead of silently discarding them (which previously surfaced
        // later as a panic in `serialize_value`).
        match serde_json::to_value(key)? {
            serde_json::Value::String(s) => self.key = Some(s),
            _ => return Err(Error::UnsupportedShape("non-string map key")),
        }

        Ok(())
    }

    fn serialize_value<T: ?Sized>(&mut self, value: &T) -> Result<(), Self::Error>
    where
        T: Serialize,
    {
        let key = self
            .key
            .take()
            .ok_or(Error::UnsupportedShape("map value serialized before its key"))?;

        let part = value.serialize(PartSerializer { recorder: self.recorder.clone() })?;

        take_mut::take(&mut self.form, |f| f.part(key, part));
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        if self.key.is_some() {
            return Err(Error::UnsupportedShape("map ended before the pending key's value"));
        }
        Ok(self.form)
    }
}

impl Serializer for PartSerializer {
    type Ok = Part;
    type Error = Error;

    type SerializeStruct = JsonPartSerializer;
    type SerializeSeq = JsonPartSerializer;

    // Unimplemented
    type SerializeTuple = Impossible<Self::Ok, Self::Error>;
    type SerializeTupleStruct = Impossible<Self::Ok, Self::Error>;
    type SerializeTupleVariant = Impossible<Self::Ok, Self::Error>;
    type SerializeMap = Impossible<Self::Ok, Self::Error>;
    type SerializeStructVariant = Impossible<Self::Ok, Self::Error>;

    fn serialize_bool(self, v: bool) -> Result<Self::Ok, Self::Error> {
        Ok(Part::text(v.to_string()))
    }

    fn serialize_i8(self, v: i8) -> Result<Self::Ok, Self::Error> {
        Ok(Part::text(v.to_string()))
    }

    fn serialize_i16(self, v: i16) -> Result<Self::Ok, Self::Error> {
        Ok(Part::text(v.to_string()))
    }

    fn serialize_i32(self, v: i32) -> Result<Self::Ok, Self::Error> {
        Ok(Part::text(v.to_string()))
    }

    fn serialize_i64(self, v: i64) -> Result<Self::Ok, Self::Error> {
        Ok(Part::text(v.to_string()))
    }

    fn serialize_u8(self, v: u8) -> Result<Self::Ok, Self::Error> {
        Ok(Part::text(v.to_string()))
    }

    fn serialize_u16(self, v: u16) -> Result<Self::Ok, Self::Error> {
        Ok(Part::text(v.to_string()))
    }

    fn serialize_u32(self, v: u32) -> Result<Self::Ok, Self::Error> {
        Ok(Part::text(v.to_string()))
    }

    fn serialize_u64(self, v: u64) -> Result<Self::Ok, Self::Error> {
        Ok(Part::text(v.to_string()))
    }

    fn serialize_f32(self, v: f32) -> Result<Self::Ok, Self::Error> {
        Ok(Part::text(v.to_string()))
    }

    fn serialize_f64(self, v: f64) -> Result<Self::Ok, Self::Error> {
        Ok(Part::text(v.to_string()))
    }

    fn serialize_char(self, v: char) -> Result<Self::Ok, Self::Error> {
        Ok(Part::text(v.to_string()))
    }

    fn serialize_str(self, v: &str) -> Result<Self::Ok, Self::Error> {
        if let Some(id) = attach_id_of(v) {
            self.recorder.lock().unwrap().push(id);
        }
        Ok(Part::text(v.to_owned()))
    }

    fn serialize_bytes(self, v: &[u8]) -> Result<Self::Ok, Self::Error> {
        Ok(Part::bytes(v.to_owned()))
    }

    fn serialize_some<T: ?Sized>(self, value: &T) -> Result<Self::Ok, Self::Error>
    where
        T: Serialize,
    {
        value.serialize(self)
    }

    fn serialize_unit_variant(
        self,
        _: &'static str,
        _: u32,
        variant_name: &'static str,
    ) -> Result<Self::Ok, Self::Error> {
        Ok(Part::text(variant_name))
    }

    fn serialize_struct(
        self,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        Ok(JsonPartSerializer {
            buf: Vec::new(),
            recorder: self.recorder.clone(),
            state: PartSerializerStructState::Empty,
        })
    }

    fn serialize_seq(self, _: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        Ok(JsonPartSerializer {
            buf: Vec::new(),
            recorder: self.recorder.clone(),
            state: PartSerializerStructState::Empty,
        })
    }

    fn serialize_newtype_struct<T: ?Sized>(
        self,
        _: &'static str,
        value: &T,
    ) -> Result<Self::Ok, Self::Error>
    where
        T: Serialize,
    {
        value.serialize(self)
    }

    // Unimplemented

    fn serialize_none(self) -> Result<Self::Ok, Self::Error> {
        // Generated payloads use `#[serde_with::skip_serializing_none]`, so
        // `None` never reaches a part. A custom payload that serializes
        // `None` as a field value gets a typed error instead of a panic.
        Err(Error::UnsupportedShape("`None` field value (skip serializing `None`s)"))
    }

    fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
        Err(Error::UnsupportedShape("unit field value"))
    }

    fn serialize_unit_struct(self, _: &'static str) -> Result<Self::Ok, Self::Error> {
        Err(Error::UnsupportedShape("unit struct field value"))
    }

    fn serialize_newtype_variant<T: ?Sized>(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _value: &T,
    ) -> Result<Self::Ok, Self::Error>
    where
        T: Serialize,
    {
        Err(Error::UnsupportedShape("newtype variant field value"))
    }

    fn serialize_tuple(self, _: usize) -> Result<Self::SerializeTuple, Self::Error> {
        Err(Error::UnsupportedShape("tuple field value"))
    }

    fn serialize_tuple_struct(
        self,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleStruct, Self::Error> {
        Err(Error::UnsupportedShape("tuple struct field value"))
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleVariant, Self::Error> {
        Err(Error::UnsupportedShape("tuple variant field value"))
    }

    fn serialize_map(self, _: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        Err(Error::UnsupportedShape("map field value"))
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        Err(Error::UnsupportedShape("struct variant field value"))
    }
}

impl JsonPartSerializer {
    fn append(
        &mut self,
        opening: u8,
        write_value: impl FnOnce(&mut Vec<u8>) -> serde_json::Result<()>,
    ) -> Result<(), Error> {
        let start = self.buf.len();
        self.buf.push(match self.state {
            PartSerializerStructState::Empty => opening,
            PartSerializerStructState::Rest => b',',
        });

        if let Err(error) = write_value(&mut self.buf) {
            // Preserve the previous state if the caller handles the error and
            // continues serializing another field or array element.
            self.buf.truncate(start);
            return Err(error.into());
        }

        self.state = PartSerializerStructState::Rest;
        Ok(())
    }
}

impl SerializeStruct for JsonPartSerializer {
    type Ok = Part;
    type Error = Error;

    fn serialize_field<T: ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error>
    where
        T: Serialize,
    {
        self.append(b'{', |buf| {
            serde_json::to_writer(&mut *buf, &key)?;
            buf.push(b':');
            serde_json::to_writer(buf, value)
        })
    }

    fn end(mut self) -> Result<Self::Ok, Self::Error> {
        use PartSerializerStructState::*;

        match self.state {
            Empty => Ok(Part::text(empty_json_object())),
            Rest => {
                record_attach_ids(&self.buf, &self.recorder);
                self.buf.push(b'}');

                Ok(Part::text(String::from_utf8(self.buf).map_err(|error| {
                    Error::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, error))
                })?))
            }
        }
    }
}

impl SerializeSeq for JsonPartSerializer {
    type Ok = Part;

    type Error = Error;

    fn serialize_element<T: ?Sized>(&mut self, value: &T) -> Result<(), Self::Error>
    where
        T: Serialize,
    {
        self.append(b'[', |buf| serde_json::to_writer(buf, value))
    }

    fn end(mut self) -> Result<Self::Ok, Self::Error> {
        use PartSerializerStructState::*;

        match self.state {
            Empty => Ok(Part::text("[]")),
            Rest => {
                record_attach_ids(&self.buf, &self.recorder);
                self.buf.push(b']');

                Ok(Part::text(String::from_utf8(self.buf).map_err(|error| {
                    Error::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, error))
                })?))
            }
        }
    }
}

#[cfg(test)]
mod map_state_tests {
    use http_body_util::BodyExt as _;
    use reqwest::Client;

    use super::*;

    fn map() -> MultipartMapSerializer {
        MultipartMapSerializer {
            form: Form::new(),
            key: None,
            recorder: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn unsupported<T>(result: Result<T, Error>) {
        assert!(matches!(result, Err(Error::UnsupportedShape(_))));
    }

    async fn body(form: Form) -> String {
        let mut request =
            Client::new().post("http://localhost.invalid").multipart(form).build().unwrap();
        let bytes = request.body_mut().take().unwrap().collect().await.unwrap().to_bytes();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    #[tokio::test]
    async fn second_key_is_rejected_and_pending_key_retained() {
        let mut state = map();
        state.serialize_key(&"k1").unwrap();
        // A second key while k1 awaits its value is rejected and does not
        // overwrite the retained pending key.
        unsupported(state.serialize_key(&"k2"));
        state.serialize_value(&"v1").unwrap();
        let body = body(state.end().unwrap()).await;
        assert!(body.contains("v1"), "{body}");
        assert!(body.contains("k1"), "{body}");
        assert!(!body.contains("k2"), "{body}");
    }

    #[test]
    fn pending_key_at_end_is_rejected() {
        let mut state = map();
        state.serialize_key(&"k1").unwrap();
        unsupported(state.end());
    }

    #[tokio::test]
    async fn value_without_key_is_rejected_and_state_recovers() {
        let mut state = map();
        unsupported(state.serialize_value(&"v"));
        state.serialize_key(&"k1").unwrap();
        state.serialize_value(&"v1").unwrap();
        let body = body(state.end().unwrap()).await;
        assert!(body.contains("v1"), "{body}");
    }

    #[tokio::test]
    async fn failed_value_consumes_its_key_and_preserves_completed_parts() {
        let mut state = map();
        state.serialize_key(&"k1").unwrap();
        state.serialize_value(&"v1").unwrap();
        state.serialize_key(&"k2").unwrap();
        // Tuple values are unsupported by PartSerializer: the attempt
        // fails, k2 is consumed, and k1's part is unchanged.
        unsupported(state.serialize_value(&(1_u32, 2_u32)));
        state.serialize_key(&"k3").unwrap();
        state.serialize_value(&"v3").unwrap();
        let body = body(state.end().unwrap()).await;
        assert!(body.contains("v1"), "{body}");
        assert!(body.contains("v3"), "{body}");
        assert!(!body.contains("k2"), "{body}");
    }

    #[tokio::test]
    async fn ordered_entries_serialize_unchanged() {
        let mut state = map();
        state.serialize_key(&"a").unwrap();
        state.serialize_value(&"first-val").unwrap();
        state.serialize_key(&"b").unwrap();
        state.serialize_value(&"second-val").unwrap();
        let body = body(state.end().unwrap()).await;
        let a = body.find("first-val").expect("first value");
        let b = body.find("second-val").expect("second value");
        assert!(a < b, "{body}");
    }
}
