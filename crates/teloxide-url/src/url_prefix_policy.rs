/// Whether a colon can belong to the leading URL scheme, not to the body.
pub(crate) fn leading_scheme_colon(colon: usize, first_delimiter: usize) -> bool {
    0 < colon && colon < first_delimiter
}
