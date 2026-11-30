/// Looks up a UTF-16 boundary in a strictly increasing boundary table.
///
/// This helper is kept independent of string iteration so it can be translated
/// separately from Rust's string and character APIs.
pub(super) fn byte_offset_in(boundaries: &[(usize, usize)], utf16: usize) -> Option<usize> {
    let (mut low, mut high) = (0, boundaries.len());
    while low < high {
        let middle = low + (high - low) / 2;
        let (boundary, byte) = boundaries[middle];
        if boundary < utf16 {
            low = middle + 1;
        } else if boundary > utf16 {
            high = middle;
        } else {
            return Some(byte);
        }
    }
    None
}

/// Maps a non-empty UTF-16 range to its UTF-8 byte endpoints.
///
/// This function is kept independent of string iteration so it can be
/// translated separately from Rust's string and character APIs.
#[allow(clippy::question_mark)] // The pinned Aeneas extractor does not support Option's `?` or combinators.
pub(super) fn byte_range_in(
    boundaries: &[(usize, usize)],
    offset: usize,
    length: usize,
) -> Option<(usize, usize)> {
    if length == 0 {
        return None;
    }
    let end = match offset.checked_add(length) {
        Some(end) => end,
        None => return None,
    };
    let start = match byte_offset_in(boundaries, offset) {
        Some(start) => start,
        None => return None,
    };
    let stop = match byte_offset_in(boundaries, end) {
        Some(stop) => stop,
        None => return None,
    };
    Some((start, stop))
}
