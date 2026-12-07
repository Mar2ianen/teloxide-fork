/// Canonical UTF-8 body for a JSON object with no serialized fields.
#[inline]
pub(crate) const fn empty_json_object() -> &'static str {
    "{}"
}
