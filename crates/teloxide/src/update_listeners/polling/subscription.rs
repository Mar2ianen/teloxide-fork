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

/// A dispatch consumes the drop permission before the request can escape.
/// Only an explicit rejection of that initial drop re-arms it. An ordinary
/// request, or an outcome that does not prove rejection, cannot re-arm it.
/// The async caller records dispatch before handing the request to transport.
#[inline]
pub(crate) fn after_drop_attempt(
    consumed: bool,
    initial_drop: bool,
    explicitly_rejected: bool,
) -> bool {
    if initial_drop {
        !explicitly_rejected
    } else {
        consumed
    }
}
