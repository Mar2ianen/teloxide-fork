/// Return the strongest server-failure evidence, or zero when absent.
// Use primitive comparisons in the extracted Formal boundary.
#[allow(clippy::manual_range_contains)]
pub(crate) fn server_failure_code(http: u16, envelope: u16) -> u16 {
    if 500 <= http && http <= 599 {
        http
    } else if 500 <= envelope && envelope <= 599 {
        envelope
    } else {
        0
    }
}
