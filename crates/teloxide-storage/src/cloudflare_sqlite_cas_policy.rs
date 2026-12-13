//! Admission policy for versioned writes to the Durable Object SQLite store.

/// Check the comparisons performed by the storage adapter and retain the exact
/// signed revision. Zero describes an absent row, not a stored revision.
pub(crate) fn admitted_revision(
    same_handle: bool,
    same_scope: bool,
    same_key: bool,
    revision: i64,
) -> Option<i64> {
    if same_handle && same_scope && same_key && revision > 0 {
        Some(revision)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::admitted_revision;

    #[test]
    fn only_a_matching_positive_revision_is_admitted_without_rounding() {
        let cases = [
            (i64::MIN, None),
            (-1, None),
            (0, None),
            (1, Some(1)),
            ((1_i64 << 53) + 1, Some((1_i64 << 53) + 1)),
            (i64::MAX, Some(i64::MAX)),
        ];
        for bits in 0..8 {
            for (revision, expected) in cases {
                assert_eq!(
                    admitted_revision(bits & 4 != 0, bits & 2 != 0, bits & 1 != 0, revision),
                    if bits == 7 { expected } else { None },
                    "identity bits {bits:03b}, revision {revision}",
                );
            }
        }
    }
}
