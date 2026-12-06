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
/// missing branch and returns the value to persist and the value to return.
/// For a well-behaved `Clone` — one that preserves semantic value — the
/// persisted state and the returned state are semantically equal even when
/// `Default::default` is nondeterministic; identity (e.g. pointer equality)
/// is not guaranteed for arbitrary `Clone` implementations, and storage
/// round-trip effects are outside this function.
///
/// The source-linked Lean proof covers the `u64` instance of this policy
/// (`model_fresh_policy_u64`): it pins the pair identity of the store/return
/// slots only. No generic persistence theorem is claimed for arbitrary
/// production `D: Clone`.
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
