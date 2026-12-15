//! Admission policy for versioned writes and leases in the Durable Object
//! SQLite store.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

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

/// Current time as Unix milliseconds, saturated to `i64::MAX`. A clock set
/// before the Unix epoch reads as the epoch, so deadlines derived from it
/// are already expired rather than wrapping negative.
pub(crate) fn now_unix_ms() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(elapsed) => i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX),
        Err(_) => 0,
    }
}

/// `now_ms + ttl` saturated to the `i64` range. A TTL whose millisecond
/// count overflows `i64` saturates the sum to `i64::MAX` (the row then
/// looks permanently live until released or fenced out by expiry logic
/// comparing against a saturated `now`); no wrap to a past deadline.
pub(crate) fn deadline_unix_ms(now_ms: i64, ttl: Duration) -> i64 {
    now_ms.saturating_add(i64::try_from(ttl.as_millis()).unwrap_or(i64::MAX))
}

/// Admissibility of a lease acquisition against a stored deadline: the
/// row may be taken over exactly when its deadline has been reached
/// (`deadline <= now`), mirroring the `WHERE` clause of the acquisition
/// statement. A zero-TTL acquisition stores `deadline == now`, which this
/// admits on the next attempt.
#[cfg(test)]
pub(crate) fn acquire_admissible(stored_deadline_ms: i64, now_ms: i64) -> bool {
    stored_deadline_ms <= now_ms
}

/// Admissibility of a renewal against a stored deadline: renewal requires
/// a strictly live lease (`deadline > now`), mirroring the `WHERE` clause
/// of the renewal statement.
#[cfg(test)]
pub(crate) fn renew_admissible(stored_deadline_ms: i64, now_ms: i64) -> bool {
    stored_deadline_ms > now_ms
}

/// Convert a stored fencing counter to a lease fencing token. Stored
/// fencing starts at 1 and only increases, so zero or negative values
/// (corruption) are rejected.
pub(crate) fn fencing_token(raw: i64) -> Option<u64> {
    match u64::try_from(raw) {
        Ok(token) if token > 0 => Some(token),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        acquire_admissible, admitted_revision, deadline_unix_ms, fencing_token, now_unix_ms,
        renew_admissible,
    };
    use std::time::Duration;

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

    #[test]
    fn deadline_addition_saturates_without_wrapping() {
        assert_eq!(deadline_unix_ms(1_000, Duration::from_millis(250)), 1_250);
        assert_eq!(deadline_unix_ms(1_000, Duration::ZERO), 1_000);
        assert_eq!(deadline_unix_ms(i64::MAX - 5, Duration::from_secs(10)), i64::MAX);
        assert_eq!(deadline_unix_ms(i64::MAX, Duration::from_secs(10)), i64::MAX);
        // A TTL beyond the i64 millisecond range saturates, never wraps past.
        assert_eq!(deadline_unix_ms(0, Duration::from_secs(u64::MAX)), i64::MAX);
        assert_eq!(deadline_unix_ms(1_000, Duration::new(u64::MAX, 999_999_999)), i64::MAX);
        // Negative `now` (only reachable from synthetic inputs) still adds.
        assert_eq!(deadline_unix_ms(-500, Duration::from_millis(250)), -250);
    }

    #[test]
    fn zero_ttl_deadline_is_immediately_takable_and_not_renewable() {
        let now = 42_000;
        let stored = deadline_unix_ms(now, Duration::ZERO);
        assert!(acquire_admissible(stored, now));
        assert!(!renew_admissible(stored, now));
    }

    #[test]
    fn acquire_and_renew_boundaries_are_complementary() {
        let now = 7_500;
        for stored in [now - 1, now, now + 1] {
            assert_eq!(acquire_admissible(stored, now), stored <= now, "stored {stored}");
            assert_eq!(renew_admissible(stored, now), stored > now, "stored {stored}");
            assert_ne!(acquire_admissible(stored, now), renew_admissible(stored, now));
        }
    }

    #[test]
    fn fencing_token_requires_a_positive_counter() {
        assert_eq!(fencing_token(i64::MIN), None);
        assert_eq!(fencing_token(-1), None);
        assert_eq!(fencing_token(0), None);
        assert_eq!(fencing_token(1), Some(1));
        assert_eq!(fencing_token(i64::MAX), Some(i64::MAX as u64));
    }

    #[test]
    fn now_unix_ms_is_a_current_epoch_time_and_monotonic() {
        let first = now_unix_ms();
        // Any clock past 2001-09-09 satisfies this; guards against a
        // constant-zero stub.
        assert!(first > 1_000_000_000_000, "now_unix_ms() = {first}");
        assert!(now_unix_ms() >= first);
    }
}
