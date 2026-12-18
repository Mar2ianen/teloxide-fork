/// Canonical UTF-8 body for a JSON object with no serialized fields.
pub(crate) const EMPTY_JSON_OBJECT: &[u8; 2] = b"{}";

const EMPTY_JSON_OBJECT_TEXT: &str = match std::str::from_utf8(EMPTY_JSON_OBJECT) {
    Ok(body) => body,
    Err(_) => panic!("the canonical empty JSON object is ASCII"),
};

/// The canonical body as text, validated at compile time.
#[inline]
pub(crate) const fn empty_json_object() -> &'static str {
    EMPTY_JSON_OBJECT_TEXT
}

/// Continue using the original form only while every upload fits and its
/// canonical attachment name is distinct from the already accepted names.
#[inline]
pub(crate) const fn keep_attachment_name(has_capacity: bool, already_seen: bool) -> bool {
    has_capacity && !already_seen
}
