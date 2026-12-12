//! Engagement math: rates, segments, and retention cohorts.
//!
//! All functions are pure over caller-supplied counts. Day indices are
//! caller-defined (e.g. days since epoch in the render timezone).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Share of members who wrote at least once. `None` on zero members.
pub fn engagement_rate(active_users: u64, total_members: u64) -> Option<f64> {
    if total_members == 0 {
        return None;
    }
    Some(active_users as f64 / total_members as f64)
}

/// Share of reply messages among all messages. `None` on zero input.
pub fn reply_share(replied_messages: u64, total_messages: u64) -> Option<f64> {
    if total_messages == 0 {
        return None;
    }
    Some(replied_messages as f64 / total_messages as f64)
}

/// ChatKeeper-style audience segment for one user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UserSegment {
    /// Present under 14 days with at least one message.
    New,
    /// Writing on more than 30 distinct days.
    Regular,
    /// Everyone else with at least one message.
    Active,
}

/// `days_present`: days since first seen; `active_days`: distinct days with
/// at least one message; `messages`: total messages. Users with zero messages
/// have no segment.
pub fn segment_user(days_present: u64, active_days: u64, messages: u64) -> Option<UserSegment> {
    if messages == 0 {
        return None;
    }
    if days_present < 14 {
        Some(UserSegment::New)
    } else if active_days > 30 {
        Some(UserSegment::Regular)
    } else {
        Some(UserSegment::Active)
    }
}

/// Retention cohort table: for each cohort day (first active day), how many
/// users were active again `offset` days later. Offsets run `0..=max_offset`.
/// Input is `(user_id, day)` activity pairs; days need not be consecutive.
pub fn retention_table(activity: &[(i64, i64)], max_offset: i64) -> BTreeMap<i64, Vec<u64>> {
    let mut first_seen: BTreeMap<i64, BTreeSet<i64>> = BTreeMap::new();
    let mut active: BTreeMap<i64, BTreeSet<i64>> = BTreeMap::new();
    for &(user, day) in activity {
        first_seen.entry(user).or_default().insert(day);
        active.entry(day).or_default().insert(user);
    }
    let mut cohorts: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    for (user, days) in &first_seen {
        let cohort = *days.iter().min().expect("nonempty day set");
        cohorts.entry(cohort).or_default().push(*user);
    }
    cohorts
        .into_iter()
        .map(|(cohort, users)| {
            let row = (0..=max_offset)
                .map(|offset| {
                    // checked_add: a day beyond i64::MAX has no activity
                    // by construction — count 0, never a wrapped lookup.
                    cohort
                        .checked_add(offset)
                        .and_then(|day| active.get(&day))
                        .map(|day_users| {
                            users.iter().filter(|user| day_users.contains(user)).count() as u64
                        })
                        .unwrap_or(0)
                })
                .collect();
            (cohort, row)
        })
        .collect()
}

/// Reporting-day index for a Unix timestamp under a consumer-supplied
/// boundary: `day_start_seconds` is the number of seconds after local
/// midnight (in the consumer's UTC offset) when a reporting day begins
/// (e.g. `5 * 3600` for a 05:00 boundary). Pure floor division, correct for
/// negative timestamps.
pub fn day_index_for(unix_seconds: i64, utc_offset_seconds: i64, day_start_seconds: i64) -> i64 {
    // Saturating shift: realistic timestamps never approach the bounds,
    // but a hostile/extreme input must not overflow into the wrong sign.
    unix_seconds
        .saturating_add(utc_offset_seconds)
        .saturating_sub(day_start_seconds)
        .div_euclid(86_400)
}

/// One horizon of cumulative new-author returns: share of eligible authors
/// who wrote again on at least one day in `(first_day, first_day + horizon]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CumulativeReturn {
    pub horizon_days: i64,
    /// Authors whose full observation window `[first+1, first+horizon]`
    /// ended by the cutoff and whose first day is at/after the eligibility
    /// bound. May differ per horizon; percentages across horizons are only
    /// comparable when the eligible populations coincide.
    pub eligible: u64,
    pub returned: u64,
    /// `returned / eligible`, ratio of sums across cohorts. `None` iff
    /// `eligible == 0` (missing data is distinct from a valid zero).
    pub rate: Option<f64>,
}

/// Cumulative first-return rates (NedoBot #195 semantics), replacing the
/// exact-day interpretation of [`retention_table`] for this metric:
///
/// - an author's cohort day `D0` is their first recorded active day;
/// - authors count for horizon `N` only when `D0 >= min_first_day` and the
///   full window ended by the cutoff (`D0 + N <= cutoff_day`);
/// - an author returns for `N` iff they were active on at least one day in
///   `[D0+1, D0+N]` (returning on D3 counts for N=7/30, not N=1);
/// - aggregation is ratio-of-sums: total returned / total eligible.
///
/// Input is `(user_id, day)` activity pairs; duplicates are deduplicated.
pub fn cumulative_returns(
    activity: &[(i64, i64)],
    cutoff_day: i64,
    min_first_day: i64,
    horizons: &[i64],
) -> Vec<CumulativeReturn> {
    let mut days_by_user: BTreeMap<i64, BTreeSet<i64>> = BTreeMap::new();
    for &(user, day) in activity {
        days_by_user.entry(user).or_default().insert(day);
    }
    horizons
        .iter()
        .map(|&horizon| {
            // A non-positive horizon is a meaningless window: report it
            // as missing data (eligible 0, rate None), never a valid zero.
            if horizon <= 0 {
                return CumulativeReturn {
                    horizon_days: horizon,
                    eligible: 0,
                    returned: 0,
                    rate: None,
                };
            }
            let mut eligible = 0_u64;
            let mut returned = 0_u64;
            for days in days_by_user.values() {
                let first = *days.iter().next().expect("nonempty day set");
                // checked_add: an overflowing first+horizon ends beyond
                // any representable cutoff, i.e. the cohort is immature.
                let Some(window_end) = first.checked_add(horizon) else {
                    continue;
                };
                if first < min_first_day || window_end > cutoff_day {
                    continue;
                }
                eligible += 1;
                if days.iter().any(|&d| d > first && d <= window_end) {
                    returned += 1;
                }
            }
            CumulativeReturn {
                horizon_days: horizon,
                eligible,
                returned,
                rate: (eligible > 0).then_some(returned as f64 / eligible as f64),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_reject_empty_denominators() {
        assert_eq!(engagement_rate(15, 100), Some(0.15));
        assert_eq!(engagement_rate(0, 0), None);
        assert_eq!(reply_share(8, 10), Some(0.8));
        assert_eq!(reply_share(0, 0), None);
    }

    #[test]
    fn segments_follow_new_regular_active_rules() {
        assert_eq!(segment_user(5, 3, 10), Some(UserSegment::New));
        assert_eq!(segment_user(40, 35, 100), Some(UserSegment::Regular));
        assert_eq!(segment_user(40, 10, 100), Some(UserSegment::Active));
        assert_eq!(segment_user(5, 0, 0), None);
    }

    #[test]
    fn day_index_respects_offset_and_boundary() {
        // UTC, boundary at 05:00 (18000s): 04:59:59 -> previous day, 05:00 -> day.
        assert_eq!(day_index_for(17_999, 0, 18_000), -1);
        assert_eq!(day_index_for(18_000, 0, 18_000), 0);
        assert_eq!(day_index_for(18_000 + 86_400, 0, 18_000), 1);
        // UTC+3 (Moscow) with 05:00 boundary: 02:00 UTC is 05:00 local.
        assert_eq!(day_index_for(7_200, 10_800, 18_000), 0);
        assert_eq!(day_index_for(7_199, 10_800, 18_000), -1);
        // Negative timestamps floor-divide correctly.
        assert_eq!(day_index_for(-1, 0, 0), -1);
        assert_eq!(day_index_for(0, 0, 0), 0);
        assert_eq!(day_index_for(86_400, 0, 0), 1);
        assert_eq!(day_index_for(-86_400, 0, 0), -1);
        assert_eq!(day_index_for(-86_401, 0, 0), -2);
    }

    #[test]
    fn day_index_extreme_timestamps_do_not_overflow() {
        // Saturating shift: no panic in debug, no sign wrap in release.
        assert!(day_index_for(i64::MAX, 3_600, 0) > 0);
        assert!(day_index_for(i64::MIN, -3_600, 0) < 0);
        assert!(day_index_for(i64::MAX, 0, i64::MIN) > 0);
    }

    #[test]
    fn cumulative_returns_nonpositive_horizons_are_missing_not_zero() {
        let results = cumulative_returns(&[(1, 10), (1, 11)], 100, 0, &[0, -5]);
        for r in &results {
            assert_eq!((r.eligible, r.returned, r.rate), (0, 0, None));
        }
        // First day near i64::MAX: window end overflows -> immature, not panic.
        let results = cumulative_returns(&[(1, i64::MAX - 1)], 100, 0, &[30]);
        assert_eq!(results[0].eligible, 0);
        assert_eq!(results[0].rate, None);
    }

    #[test]
    fn cumulative_returns_weight_by_cohort_size() {
        // Cohort A (day 0): users 1,2 both return. Cohort B (day 0 too is
        // same cohort; use separate first days): 10 users first seen day 5,
        // exactly 1 returns. Ratio of sums: 3/12, not mean of per-cohort rates.
        let mut activity: Vec<(i64, i64)> = vec![(1, 0), (1, 1), (2, 0), (2, 1)];
        for user in 10..20 {
            activity.push((user, 5));
        }
        activity.push((10, 6));
        let results = cumulative_returns(&activity, 30, 0, &[1]);
        let [r] = results.as_slice() else {
            panic!("one horizon expected");
        };
        // horizon 1: cohort day0 fully observed (0+1<=30): 2 eligible, 2 returned.
        // cohort day5: 10 eligible, 1 returned (user 10 on day 6). Total 3/12.
        assert_eq!((r.eligible, r.returned), (12, 3));
        assert_eq!(r.rate, Some(0.25));
    }

    #[test]
    fn cumulative_returns_d3_only_counts_for_7_and_30_not_1() {
        let activity = [(1, 10), (1, 13)];
        let results = cumulative_returns(&activity, 100, 0, &[1, 7, 30]);
        assert_eq!(results[0].rate, Some(0.0));
        assert_eq!(results[1].rate, Some(1.0));
        assert_eq!(results[2].rate, Some(1.0));
    }

    #[test]
    fn cumulative_returns_excludes_immature_and_pre_eligibility_cohorts() {
        // User 1 first day 90: horizon 30 window ends 120 > cutoff 100 -> immature.
        // User 2 first day 0 with min_first_day 5 -> excluded as pre-existing.
        // User 3 first day 10, returns day 11 -> eligible and returned for all.
        let activity = [(1, 90), (2, 0), (2, 1), (3, 10), (3, 11)];
        let results = cumulative_returns(&activity, 100, 5, &[1, 30]);
        let [r1, r30] = results.as_slice() else {
            panic!("two horizons expected");
        };
        // Horizon 1: user 1's window [91, 91] has fully elapsed by cutoff 100,
        // so they are eligible (but did not return); user 3 returned.
        assert_eq!((r1.eligible, r1.returned, r1.rate), (2, 1, Some(0.5)));
        assert_eq!((r30.eligible, r30.returned, r30.rate), (1, 1, Some(1.0)));
    }

    #[test]
    fn cumulative_returns_missing_data_distinct_from_zero() {
        let none = cumulative_returns(&[], 100, 0, &[7]);
        assert_eq!(none[0].eligible, 0);
        assert_eq!(none[0].rate, None);
        // Mature population with no returns is a valid zero.
        let zero = cumulative_returns(&[(1, 10)], 100, 0, &[7]);
        assert_eq!((zero[0].eligible, zero[0].returned), (1, 0));
        assert_eq!(zero[0].rate, Some(0.0));
    }

    #[test]
    fn cumulative_returns_deduplicates_and_boundary_days() {
        // Same-day duplicates collapse; return exactly on D+7 counts for 7.
        let activity = [(1, 0), (1, 0), (1, 7), (1, 7)];
        let results = cumulative_returns(&activity, 7, 0, &[7]);
        let [r7] = results.as_slice() else {
            panic!("one horizon expected");
        };
        assert_eq!((r7.eligible, r7.returned), (1, 1));
        // Cutoff 6: window [1,7] not fully observed (0+7 > 6) -> ineligible.
        let results = cumulative_returns(&activity, 6, 0, &[7]);
        let [immature] = results.as_slice() else {
            panic!("one horizon expected");
        };
        assert_eq!(immature.eligible, 0);
        assert_eq!(immature.rate, None);
    }

    #[test]
    fn cumulative_returns_monotonic_for_common_population() {
        let activity = [(1, 0), (1, 1), (2, 0), (2, 5), (3, 0)];
        let results = cumulative_returns(&activity, 100, 0, &[1, 7, 30]);
        let rates: Vec<f64> = results.iter().map(|r| r.rate.unwrap()).collect();
        assert!(rates[0] <= rates[1] && rates[1] <= rates[2], "{rates:?}");
        assert!(results.iter().all(|r| r.eligible == 3));
    }

    #[test]
    fn retention_at_i64_edge_does_not_fabricate_returns() {
        // cohort + offset overflows: the target day cannot exist, so the
        // count is 0 (not a same-day/wrapped lookup).
        let table = retention_table(&[(1, i64::MAX)], 1);
        assert_eq!(table[&i64::MAX], vec![1, 0]);
        let table = retention_table(&[(1, i64::MAX - 1), (1, i64::MAX)], 2);
        assert_eq!(table[&(i64::MAX - 1)], vec![1, 1, 0]);
    }

    #[test]
    fn retention_counts_returning_users() {
        // User 1: days 10, 12. User 2: day 10 only. User 3: days 12, 13.
        let activity = [(1, 10), (1, 12), (2, 10), (3, 12), (3, 13)];
        let table = retention_table(&activity, 3);
        assert_eq!(table[&10], vec![2, 0, 1, 0]);
        assert_eq!(table[&12], vec![1, 1, 0, 0]);
    }
}
