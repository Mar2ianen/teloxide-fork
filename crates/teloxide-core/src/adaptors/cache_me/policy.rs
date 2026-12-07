//! Pure invalidation policy for cached bot information after a self-mutating
//! Bot API call.
//!
//! Error outcomes are not classified by [`RequestError`] variant: every
//! error — reqwest, serde, I/O or a custom user error type — carries the same
//! [`MutationDisposition::Indeterminate`] disposition, because the adaptor
//! cannot classify arbitrary user error types without a trait bound on every
//! `Requester` user. Everything else — the drop decision and the outcome
//! decision — is expressed here as a total function over the disposition, and
//! is formally specified in the source-linked verification workspace (see
//! `Spec/CacheInvalidation.lean`).
//!
//! [`RequestError`]: crate::errors::RequestError

/// Semantic disposition of a self-mutating Bot API call.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MutationDisposition {
    /// The server confirmed that the mutation was applied.
    Applied,

    /// The adaptor can prove the mutation was not even sent: the request
    /// future was dropped before its first poll and never reached the wire.
    /// Error outcomes do *not* map here — the adaptor cannot classify
    /// arbitrary user error types without a trait bound on every `Requester`
    /// user, so they are treated as [`MutationDisposition::Indeterminate`].
    NotApplied,

    /// The final effect of the mutation on the server is unknown: the call
    /// was started but its outcome never became definitive.
    Indeterminate,
}

/// Decides whether a cached `getMe` result may still describe the bot after a
/// self-mutating call with the given disposition.
///
/// The cache is kept only when the adaptor can prove nothing was sent;
/// a confirmed application and an unknown outcome both make the cached
/// information potentially stale.
#[must_use]
pub(crate) const fn invalidates_cache(disposition: MutationDisposition) -> bool {
    matches!(disposition, MutationDisposition::Applied | MutationDisposition::Indeterminate)
}

/// Classifies a drop of the request future into a disposition.
///
/// A future that resolved already applied the outcome policy at its `Ready`
/// branch, and a future dropped before its first poll never reached the wire,
/// so neither can make the cache stale. A future dropped in flight after it
/// started leaves the outcome unknown.
#[must_use]
pub(crate) const fn drop_disposition(started: bool, resolved: bool) -> MutationDisposition {
    if started && !resolved {
        MutationDisposition::Indeterminate
    } else {
        MutationDisposition::NotApplied
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_applied_and_indeterminate_outcomes_invalidate() {
        assert!(invalidates_cache(MutationDisposition::Applied));
        assert!(invalidates_cache(MutationDisposition::Indeterminate));
        assert!(!invalidates_cache(MutationDisposition::NotApplied));
    }

    #[test]
    fn only_in_flight_drops_invalidate() {
        assert_eq!(drop_disposition(false, false), MutationDisposition::NotApplied);
        assert_eq!(drop_disposition(true, false), MutationDisposition::Indeterminate);
        assert_eq!(drop_disposition(false, true), MutationDisposition::NotApplied);
        assert_eq!(drop_disposition(true, true), MutationDisposition::NotApplied);
    }
}
