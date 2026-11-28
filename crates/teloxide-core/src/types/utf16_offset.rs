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
