/// MarkdownV2 opens custom emoji with image syntax, not an ordinary link.
pub(super) const CUSTOM_EMOJI_OPEN_BYTES: &[u8; 2] = b"![";
pub(super) const CUSTOM_EMOJI_OPEN: &str = match std::str::from_utf8(CUSTOM_EMOJI_OPEN_BYTES) {
    Ok(prefix) => prefix,
    Err(_) => panic!("the MarkdownV2 custom emoji opener is ASCII"),
};
