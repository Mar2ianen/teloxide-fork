use serde::{Deserialize, Serialize};

use crate::types::{Message, StarAmount};

/// Describes a service message about a successful payment for a suggested
/// post.
///
/// [The official docs](https://core.telegram.org/bots/api#suggestedpostpaid).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct SuggestedPostPaid {
    /// Message containing the suggested post. Note that the Message object in
    /// this field will not contain the reply_to_message field even if it itself
    /// is a reply.
    pub suggested_post_message: Option<Box<Message>>,

    /// Currency in which the payment was made. Currently, one of “XTR” for
    /// Telegram Stars or “TON” for toncoins
    pub currency: String,

    /// The amount of the currency that was received by the channel in
    /// nanotoncoins; for payments in toncoins only
    ///
    /// Valid amounts can exceed `u32::MAX`: [`SuggestedPostPrice`] documents
    /// nanotoncoin prices up to 10^13, so the value is stored in a 64-bit
    /// integer.
    ///
    /// A negative value can be expressed in Rust, but cannot be serialized
    /// or deserialized. `None` and `Some(0)` remain distinct.
    ///
    /// Migrating from the former `Option<u32>` field requires widening
    /// existing values before assignment:
    ///
    /// ```
    /// # use teloxide_core::types::SuggestedPostPaid;
    /// # let mut paid = SuggestedPostPaid {
    /// #     suggested_post_message: None, currency: "TON".into(),
    /// #     amount: None, star_amount: None,
    /// # };
    /// let amount: u32 = 1_000_000;
    /// paid.amount = Some(i64::from(amount));
    /// ```
    ///
    /// The former direct assignment no longer compiles:
    ///
    /// ```compile_fail,E0308
    /// # use teloxide_core::types::SuggestedPostPaid;
    /// # let mut paid = SuggestedPostPaid {
    /// #     suggested_post_message: None, currency: "TON".into(),
    /// #     amount: None, star_amount: None,
    /// # };
    /// let amount: u32 = 1_000_000;
    /// paid.amount = Some(amount);
    /// ```
    ///
    /// [`SuggestedPostPrice`]: crate::types::SuggestedPostPrice
    #[serde(
        default,
        serialize_with = "serialize_paid_amount",
        deserialize_with = "deserialize_paid_amount"
    )]
    pub amount: Option<i64>,

    /// The amount of Telegram Stars that was received by the channel; for
    /// payments in Telegram Stars only
    pub star_amount: Option<StarAmount>,
}

fn serialize_paid_amount<S>(amount: &Option<i64>, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    if amount.is_some_and(|amount| amount < 0) {
        return Err(serde::ser::Error::custom("paid amount cannot be negative"));
    }
    amount.serialize(serializer)
}

fn deserialize_paid_amount<'de, D>(deserializer: D) -> Result<Option<i64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    match Option::<i64>::deserialize(deserializer)? {
        Some(amount) if amount < 0 => {
            Err(serde::de::Error::custom("paid amount cannot be negative"))
        }
        amount => Ok(amount),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(json: &str) -> SuggestedPostPaid {
        serde_json::from_str(json).unwrap_or_else(|error| panic!("decode {json}: {error}"))
    }

    #[test]
    fn ton_amount_decodes_around_u32_max_and_the_documented_range() {
        for amount in [
            0,
            i64::from(u32::MAX) - 1,
            i64::from(u32::MAX),
            i64::from(u32::MAX) + 1,
            10_000_000_000_000,
        ] {
            let json = format!(r#"{{"currency":"TON","amount":{amount}}}"#);
            let paid = decode(&json);

            assert_eq!(paid.amount, Some(amount), "{amount}");
            assert_eq!(paid.star_amount, None, "{amount}");
            assert_eq!(serde_json::to_string(&paid).unwrap(), json, "{amount}");
            assert_eq!(decode(&serde_json::to_string(&paid).unwrap()), paid, "{amount}");
        }
    }

    #[test]
    fn still_rejects_negative_amounts() {
        let wire = r#"{"currency":"TON","amount":-1}"#;
        let error = serde_json::from_str::<SuggestedPostPaid>(wire).unwrap_err();
        assert!(error.to_string().contains("paid amount cannot be negative"), "{error}");
    }

    #[test]
    fn manual_negative_amount_fails_json_and_ron_serialization() {
        let paid = SuggestedPostPaid {
            suggested_post_message: None,
            currency: "TON".to_owned(),
            amount: Some(-1),
            star_amount: None,
        };
        let error = serde_json::to_string(&paid).unwrap_err();
        assert!(error.to_string().contains("paid amount cannot be negative"), "{error}");
        let error = ron::to_string(&paid).unwrap_err();
        assert!(error.to_string().contains("paid amount cannot be negative"), "{error}");
    }

    #[test]
    fn ron_distinguishes_omission_zero_and_positive_wide_value() {
        for amount in [None, Some(0), Some(i64::from(u32::MAX) + 1)] {
            let paid = SuggestedPostPaid {
                suggested_post_message: None,
                currency: "TON".to_owned(),
                amount,
                star_amount: None,
            };
            let encoded = ron::to_string(&paid).unwrap();
            assert_eq!(encoded.contains("amount:"), amount.is_some());
            assert_eq!(ron::from_str::<SuggestedPostPaid>(&encoded).unwrap().amount, amount);
        }
    }

    #[test]
    fn xtr_payment_without_amount_keeps_omitted_fields_omitted() {
        let paid = decode(r#"{"currency":"XTR"}"#);

        assert_eq!(paid.amount, None);
        assert_eq!(paid.star_amount, None);
        assert_eq!(serde_json::to_string(&paid).unwrap(), r#"{"currency":"XTR"}"#);
    }

    #[test]
    fn xtr_payment_decodes_the_star_amount() {
        let paid =
            decode(r#"{"currency":"XTR","star_amount":{"amount":120,"nanostar_amount":500}}"#);

        assert_eq!(paid.amount, None);
        assert_eq!(paid.star_amount, Some(StarAmount { amount: 120, nanostar_amount: Some(500) }));
    }
}
