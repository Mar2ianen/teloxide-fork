use serde::{Deserialize, Serialize};

/// Describes an amount of Telegram Stars.
///
/// Equality, ordering and hashing are numeric: they compare the total
/// amount in nanostars (`amount * 1_000_000_000 + nanostar_amount`), so an
/// omitted fractional part equals an explicit zero fraction, and a negative
/// fraction under a zero integer part orders below zero. Serialization
/// keeps the stored fields exactly as they are (an omitted fraction is not
/// invented on the wire).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug)]
#[derive(Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct StarAmount {
    /// Integer amount of Telegram Stars, rounded to 0; can be negative
    pub amount: i32,

    /// The number of 1/1000000000 shares of Telegram Stars; from -999999999 to
    /// 999999999; can be negative if and only if amount is non-positive
    pub nanostar_amount: Option<i32>,
}

impl StarAmount {
    fn total_nanostars(&self) -> i128 {
        i128::from(self.amount) * 1_000_000_000 + i128::from(self.nanostar_amount.unwrap_or(0))
    }
}

impl PartialEq for StarAmount {
    fn eq(&self, other: &Self) -> bool {
        self.total_nanostars() == other.total_nanostars()
    }
}

impl Eq for StarAmount {}

impl PartialOrd for StarAmount {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for StarAmount {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.total_nanostars().cmp(&other.total_nanostars())
    }
}

impl std::hash::Hash for StarAmount {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.total_nanostars().hash(state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn amount(amount: i32, nanostar_amount: Option<i32>) -> StarAmount {
        StarAmount { amount, nanostar_amount }
    }

    #[test]
    fn omitted_fraction_equals_zero_fraction() {
        assert_eq!(amount(1, None), amount(1, Some(0)));
        assert_eq!(amount(0, None), amount(0, Some(0)));
        assert_eq!(amount(-3, None), amount(-3, Some(0)));

        use std::{
            collections::hash_map::DefaultHasher,
            hash::{Hash, Hasher},
        };
        let hash_of = |value: &StarAmount| {
            let mut hasher = DefaultHasher::new();
            value.hash(&mut hasher);
            hasher.finish()
        };
        assert_eq!(hash_of(&amount(1, None)), hash_of(&amount(1, Some(0))));
    }

    #[test]
    fn ordering_is_numeric() {
        assert!(amount(0, Some(-5)) < amount(0, None));
        assert!(amount(0, None) < amount(0, Some(5)));
        assert!(amount(-1, Some(-500_000_000)) < amount(-1, None));
        assert!(amount(1, Some(999_999_999)) < amount(2, None));
        assert!(amount(2, None) > amount(1, Some(999_999_999)));

        let mut values =
            [amount(0, Some(-5)), amount(1, None), amount(0, None), amount(-1, Some(-1))];
        values.sort();
        assert_eq!(
            values,
            [amount(-1, Some(-1)), amount(0, Some(-5)), amount(0, None), amount(1, Some(0)),]
        );
    }

    #[test]
    fn wire_form_is_preserved_as_stored() {
        let omitted = amount(1, None);
        assert_eq!(serde_json::to_string(&omitted).unwrap(), r#"{"amount":1}"#);
        let explicit_zero = amount(1, Some(0));
        assert_eq!(
            serde_json::to_string(&explicit_zero).unwrap(),
            r#"{"amount":1,"nanostar_amount":0}"#
        );
        assert_eq!(serde_json::from_str::<StarAmount>(r#"{"amount":1}"#).unwrap(), omitted);
    }

    #[test]
    fn numeric_keys_cover_all_four_std_collections() {
        use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

        let a = amount(2, None);
        let b = amount(2, Some(0));
        let c = amount(2, Some(1));

        let mut by_hash = HashMap::from([(a.clone(), "old")]);
        assert_eq!(by_hash.insert(b.clone(), "new"), Some("old"));
        assert_eq!(by_hash.len(), 1);
        assert_eq!(by_hash[&a], "new");

        let mut by_order = BTreeMap::from([(a.clone(), "old")]);
        assert_eq!(by_order.insert(b.clone(), "new"), Some("old"));
        assert_eq!(by_order.len(), 1);
        assert_eq!(by_order[&a], "new");
        assert_eq!(HashSet::from([a.clone(), b.clone(), c.clone()]).len(), 2);
        let tree = BTreeSet::from([a.clone(), b, c.clone()]);
        assert_eq!(tree.iter().collect::<Vec<_>>(), vec![&a, &c]);
    }

    #[test]
    fn extreme_values_and_ron_preserve_the_original_representation() {
        let smallest = amount(i32::MIN, Some(-999_999_999));
        let largest = amount(i32::MAX, Some(999_999_999));
        assert!(smallest < amount(i32::MIN, None));
        assert!(amount(i32::MAX, None) < largest);
        assert!(smallest < largest);

        let pairs = [smallest, largest, amount(0, None), amount(0, Some(0))];
        for value in pairs {
            let encoded = ron::to_string(&value).unwrap();
            let decoded: StarAmount = ron::from_str(&encoded).unwrap();
            assert_eq!(decoded.amount, value.amount);
            assert_eq!(decoded.nanostar_amount, value.nanostar_amount);
        }
    }

    proptest::proptest! {
        #[test]
        fn traits_and_signed_fixed_point_oracle_agree(
            ai: i32, af in proptest::option::of(proptest::num::i32::ANY),
            bi: i32, bf in proptest::option::of(proptest::num::i32::ANY),
        ) {
            use std::{cmp::Ordering, hash::{Hash, Hasher}};
            let a = amount(ai, af);
            let b = amount(bi, bf);
            // An independent i64 difference (all i32 representations fit).
            let difference = (i64::from(ai) - i64::from(bi)) * 1_000_000_000
                + i64::from(af.unwrap_or_default()) - i64::from(bf.unwrap_or_default());
            let expected = difference.cmp(&0);
            proptest::prop_assert_eq!(a.cmp(&b), expected);
            proptest::prop_assert_eq!(a.partial_cmp(&b), Some(expected));
            proptest::prop_assert_eq!(a == b, expected == Ordering::Equal);

            // Generate numeric aliases with distinct representations deliberately
            // instead of relying on two arbitrary full-width inputs to coincide.
            let zero_fraction = amount(ai, Some(0));
            let absent_fraction = amount(ai, None);
            let hash_of = |value: &StarAmount| {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                value.hash(&mut h);
                h.finish()
            };
            proptest::prop_assert_eq!(zero_fraction.cmp(&absent_fraction), Ordering::Equal);
            proptest::prop_assert_eq!(hash_of(&zero_fraction), hash_of(&absent_fraction));
        }
    }
}
