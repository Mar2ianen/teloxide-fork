/// A normal successful response acknowledges the pending selection. A failed
/// or shutdown request does not change it.
#[inline]
pub(crate) fn after_response<T>(pending: Option<T>, succeeded: bool, stopping: bool) -> Option<T> {
    if stopping || !succeeded {
        pending
    } else {
        None
    }
}
