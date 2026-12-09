/// Returns whether `value` is in the documented `0..=100` percentage range.
pub(super) const fn is_valid(value: u8) -> bool {
    value <= 100
}

/// Returns the percentage value when it is in range, or `None` otherwise.
pub(super) const fn checked_value(value: u8) -> Option<u8> {
    if is_valid(value) {
        Some(value)
    } else {
        None
    }
}
