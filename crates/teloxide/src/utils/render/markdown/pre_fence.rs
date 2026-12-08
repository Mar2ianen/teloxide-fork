/// Close the fence without adding a newline to the source text.
pub(super) const fn pre_close_bytes() -> [u8; 3] {
    let grave = b'`';
    [grave, grave, grave]
}
pub(super) const PRE_CLOSE: &str = match std::str::from_utf8(&pre_close_bytes()) {
    Ok(fence) => fence,
    Err(_) => panic!("the MarkdownV2 pre closer is ASCII"),
};
