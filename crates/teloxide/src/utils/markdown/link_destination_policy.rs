// Both capacity calculation and emission use the same byte classifier.
pub(crate) fn link_url_escape(byte: u8) -> bool {
    matches!(byte, b'`' | b')' | b'\\')
}
