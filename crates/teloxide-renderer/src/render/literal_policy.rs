/// The Telegram MarkdownV2 reserved characters in an ordinary text span.
#[inline]
pub(crate) fn markdown_reserved(scalar: u32) -> bool {
    matches!(
        scalar,
        0x21 | 0x23
            | 0x28
            | 0x29
            | 0x2a
            | 0x2b
            | 0x2d
            | 0x2e
            | 0x3d
            | 0x3e
            | 0x5b
            | 0x5c
            | 0x5d
            | 0x5f
            | 0x60
            | 0x7b
            | 0x7c
            | 0x7d
            | 0x7e
    )
}

/// The ASCII character denoting an HTML replacement, or zero for no
/// replacement.
#[inline]
pub(crate) fn html_escape_kind(scalar: u32) -> u8 {
    match scalar {
        0x26 => b'&',
        0x3c => b'<',
        0x3e => b'>',
        _ => 0,
    }
}
