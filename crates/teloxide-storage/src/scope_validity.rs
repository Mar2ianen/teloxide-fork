// Use a byte bound before scanning. Accepted scope characters are ASCII,
// so byte validation is equivalent to the public character grammar.
pub(super) fn scope_is_valid(scope: &str) -> bool {
    let bytes = scope.as_bytes();
    if !(1..=128).contains(&bytes.len()) {
        return false;
    }
    bytes[0].is_ascii_alphanumeric()
        && bytes[bytes.len() - 1].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
}
