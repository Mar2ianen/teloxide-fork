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
}
