pub(super) fn italic_needs_separator(bytes: &[u8]) -> bool {
    bytes.len() >= 2 && bytes[0] == b'_' && bytes[1] == b'_'
}

pub(super) fn underline_needs_separator(bytes: &[u8]) -> bool {
    let len = bytes.len();
    if len == 0 || bytes[len - 1] != b'_' {
        return false;
    }

    let mut slash_odd = false;
    let mut remaining = len - 1;
    while remaining > 0 && bytes[remaining - 1] == b'\\' {
        slash_odd = !slash_odd;
        remaining -= 1;
    }
    !slash_odd
}
