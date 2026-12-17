// Keep the input adapter separate from the byte predicate so that the
// latter can be extracted without assuming a model of Rust strings.
pub(super) fn scope_is_valid(scope: &str) -> bool {
    scope_bytes_are_valid(scope.as_bytes())
}

#[allow(clippy::manual_is_ascii_check, clippy::manual_range_contains)]
fn ascii_alphanumeric(b: u8) -> bool {
    (b >= b'0' && b <= b'9') || (b >= b'A' && b <= b'Z') || (b >= b'a' && b <= b'z')
}

pub(super) fn scope_bytes_are_valid(bytes: &[u8]) -> bool {
    let len = bytes.len();
    if len == 0 || len > 128 {
        return false;
    }
    if !ascii_alphanumeric(bytes[0]) || !ascii_alphanumeric(bytes[len - 1]) {
        return false;
    }

    let mut i = 0;
    while i < len {
        let b = bytes[i];
        if !ascii_alphanumeric(b) && !matches!(b, b'_' | b'-' | b'.' | b':') {
            return false;
        }
        i += 1;
    }
    true
}
