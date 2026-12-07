/// A trailing underscore is structural iff preceded by an even number of
/// backslashes.
pub(crate) fn needs_underline_separator(bytes: &[u8]) -> bool {
    let len = bytes.len();
    if len == 0 || bytes[len - 1] != b'_' {
        return false;
    }

    let mut i = len - 1;
    let mut unescaped = true;
    while i != 0 && bytes[i - 1] == b'\\' {
        i -= 1;
        unescaped = !unescaped;
    }
    unescaped
}
