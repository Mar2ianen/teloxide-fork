//! Pure decision core of
//! [`Dialogue::get_or_default`](super::Dialogue::get_or_default).
//!
//! The helper is kept free of storage effects (async calls, `Storage`,
//! `ChatId`) so that the exact production source can be extracted and formally
//! verified; see `verification/dialogue/`.

/// The outcome of looking up a dialogue that may be absent.
///
/// `Existing` passes the stored state through and stores nothing; `Fresh`
/// stores the newly generated state and returns the very same value, so the
/// returned state always matches the persisted one even when `D::default` is
/// nondeterministic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup<D> {
    Existing(D),
    Fresh(D),
}

/// Decides the outcome of `get_or_default` for a dialogue lookup.
///
/// This is the single canonical owner of the decision; the async wrapper in
/// `Dialogue::get_or_default` only applies the storage effects it requests.
pub fn decide<D>(existing: Option<D>, fresh: D) -> Lookup<D> {
    match existing {
        Some(d) => Lookup::Existing(d),
        None => Lookup::Fresh(fresh),
    }
}

#[cfg(test)]
mod tests {
    use super::{decide, Lookup};

    #[test]
    fn existing_passes_through_without_storing() {
        assert_eq!(decide(Some(7), 42), Lookup::Existing(7));
    }

    #[test]
    fn fresh_is_stored_and_returned() {
        assert_eq!(decide(None::<u8>, 42), Lookup::Fresh(42));
    }
}
