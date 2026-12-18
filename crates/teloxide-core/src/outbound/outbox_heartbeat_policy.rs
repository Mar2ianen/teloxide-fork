/// Admit the original deadline only when the runtime's timer rounding fits.
/// The candidate and rounding flag come from checked operations on the same
/// opaque instant; this helper does not implement a platform clock.
pub(crate) fn admit_timer_deadline<T>(candidate: Option<T>, rounding_fits: bool) -> Option<T> {
    if rounding_fits {
        candidate
    } else {
        None
    }
}
