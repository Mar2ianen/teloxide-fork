use serde::{Deserialize, Serialize, Serializer};

use crate::types::{Message, StarAmount};

/// Describes a service message about a successful payment for a suggested
/// post.
///
/// [The official docs](https://core.telegram.org/bots/api#suggestedpostpaid).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Deserialize)]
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
    /// Serialization invariant: the amount must be non-negative. Decoding
    /// rejects negative values, and serializing a manually constructed
    /// negative amount fails with the same error instead of emitting a
    /// value that could not be decoded back. `None` (omitted) and `Some(0)`
    /// remain distinct and both round-trip.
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
    #[serde(default, deserialize_with = "deserialize_paid_amount")]
    pub amount: Option<i64>,

    /// The amount of Telegram Stars that was received by the channel; for
    /// payments in Telegram Stars only
    pub star_amount: Option<StarAmount>,
}

/// Wire shape for serialization, mirroring the derived field order and
/// omission semantics of [`SuggestedPostPaid`].
#[serde_with::skip_serializing_none]
#[derive(Serialize)]
struct SuggestedPostPaidWire<'a> {
    suggested_post_message: Option<&'a Message>,
    currency: &'a str,
    amount: Option<i64>,
    star_amount: Option<&'a StarAmount>,
}

impl Serialize for SuggestedPostPaid {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        // Enforce the same non-negative invariant as decoding, so a
        // manually constructed invalid amount fails at encode time
        // instead of producing undecodable wire bytes.
        if self.amount.is_some_and(|amount| amount < 0) {
            return Err(serde::ser::Error::custom("paid amount cannot be negative"));
        }
        SuggestedPostPaidWire {
            suggested_post_message: self.suggested_post_message.as_deref(),
            currency: &self.currency,
            amount: self.amount,
            star_amount: self.star_amount.as_ref(),
        }
        .serialize(serializer)
    }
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
    fn manual(amount: Option<i64>) -> SuggestedPostPaid {
        SuggestedPostPaid {
            suggested_post_message: None,
            currency: "TON".to_owned(),
            amount,
            star_amount: None,
        }
    }

    #[test]
    fn manual_negative_amount_is_rejected_at_serialization() {
        // Encoding must fail with the same invariant as decoding instead
        // of emitting bytes that could not be decoded back.
        let paid = manual(Some(-1));
        let json_error = serde_json::to_string(&paid).unwrap_err();
        assert!(json_error.to_string().contains("paid amount cannot be negative"), "{json_error}");
        let cbor_error = serde_cbor::to_vec(&paid).unwrap_err();
        assert!(cbor_error.to_string().contains("paid amount cannot be negative"), "{cbor_error}");
    }

    #[test]
    fn cbor_round_trips_preserve_omission_zero_and_wide_amounts() {
        for paid in [
            manual(None),
            manual(Some(0)),
            manual(Some(i64::from(u32::MAX) + 1)),
            manual(Some(10_000_000_000_000)),
            SuggestedPostPaid {
                suggested_post_message: None,
                currency: "XTR".to_owned(),
                amount: None,
                star_amount: Some(StarAmount { amount: 120, nanostar_amount: Some(500) }),
            },
        ] {
            let bytes = serde_cbor::to_vec(&paid).unwrap();
            assert_eq!(serde_cbor::from_slice::<SuggestedPostPaid>(&bytes).unwrap(), paid);
        }

        // Negative CBOR amounts are rejected on decode, like JSON.
        let negative =
            serde_cbor::to_vec(&serde_json::json!({"currency": "TON", "amount": -1})).unwrap();
        let error = serde_cbor::from_slice::<SuggestedPostPaid>(&negative).unwrap_err();
        assert!(error.to_string().contains("paid amount cannot be negative"), "{error}");
    }
}
