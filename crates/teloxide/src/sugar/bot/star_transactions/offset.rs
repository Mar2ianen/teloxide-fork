pub(super) fn advance_star_transaction_offset(offset: u32, page_len: usize) -> Option<u32> {
    match u32::try_from(page_len) {
        Ok(page_len) => offset.checked_add(page_len),
        Err(_) => None,
    }
}
