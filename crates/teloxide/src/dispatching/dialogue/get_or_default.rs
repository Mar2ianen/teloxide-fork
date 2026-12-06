//! Pure store/return policy of
//! [`Dialogue::get_or_default`](super::Dialogue::get_or_default).
//!
//! The helper is kept free of storage effects (async calls, `Storage`,
//! `ChatId`) so that the exact production source can be extracted and
//! formally verified; see `verification/utf16/`.
//!
//! Laziness is enforced by the call site, not here: `D::default()` is
//! constructed by the caller exactly once and only after the lookup returned
//! `None`, so a stored dialogue never triggers a `Default` invocation.

/// Store-and-return policy for a freshly initialized dialogue.
///
/// Receives the single `D::default()` value constructed by the caller in the
/// missing branch and returns the value to persist and the value to return —
/// the very same value, so the saved state always matches the returned one
/// even when `Default::default` is nondeterministic.
pub fn fresh_policy<D: Clone>(default: D) -> (D, D) {
    (default.clone(), default)
}

#[cfg(test)]
mod tests {
    use super::fresh_policy;

    #[test]
    fn fresh_policy_stores_and_returns_the_same_value() {
        let (to_store, to_return) = fresh_policy(42u8);
        assert_eq!(to_store, 42);
        assert_eq!(to_return, 42);
    }
}
