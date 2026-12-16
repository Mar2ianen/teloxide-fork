use derive_more::derive::From;
use serde::{Deserialize, Serialize};

use crate::types::{OrderInfo, User};

/// Unique query identifier.
#[derive(
    Default,
    Clone,
    Debug,
    derive_more::Display,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    From
)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(transparent)]
#[from(&'static str, String)]
pub struct PreCheckoutQueryId(pub String);

/// This object contains information about an incoming pre-checkout query.
///
/// [The official docs](https://core.telegram.org/bots/api#precheckoutquery).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct PreCheckoutQuery {
    /// Unique query identifier.
    pub id: PreCheckoutQueryId,

    /// User who sent the query.
    pub from: User,

    /// Three-letter ISO 4217 currency code, see [more on currencies]. Pass
    /// `XTR` for payments in [Telegram Stars].
    ///
    /// [more on currencies]: https://core.telegram.org/bots/payments#supported-currencies
    /// [Telegram Stars]: https://t.me/BotNews/90
    pub currency: String,

    /// Total price in the _smallest units_ of the currency (integer, **not**
    /// float/double). For example, for a price of `US$ 1.45` pass `amount =
    /// 145`. See the exp parameter in [`currencies.json`], it shows the number
    /// of digits past the decimal point for each currency (2 for the
    /// majority of currencies).
    ///
    /// [`currencies.json`]: https://core.telegram.org/bots/payments/currencies.json
    ///
    /// The nonnegative TDLib int53 wire range is validated on read and write.
    #[serde(with = "super::payment_total_wire")]
    #[cfg_attr(test, schemars(with = "u64", range(max = 9_007_199_254_740_991_u64)))]
    pub total_amount: u64,

    /// Bot specified invoice payload.
    pub invoice_payload: String,

    /// Identifier of the shipping option chosen by the user.
    pub shipping_option_id: Option<String>,

    /// Order info provided by the user.
    ///
    /// ```compile_fail,E0308
    /// use teloxide_core::types::{PreCheckoutQuery, OrderInfo};
    /// fn old(value: PreCheckoutQuery) -> OrderInfo { value.order_info }
    /// ```
    /// ```
    /// use teloxide_core::types::{OrderInfo, PreCheckoutQuery};
    /// fn migrated(value: PreCheckoutQuery) -> Option<OrderInfo> {
    ///     value.order_info
    /// }
    /// ```
    pub order_info: Option<OrderInfo>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user() -> User {
        serde_json::from_str(r#"{"id":7,"is_bot":false,"first_name":"Ann"}"#).unwrap()
    }

    #[test]
    fn order_info_presence_round_trips() {
        let base = format!(
            r#"{{"id":"q1","from":{},"currency":"USD","total_amount":145,"invoice_payload":"p""#,
            serde_json::to_string(&user()).unwrap()
        );

        let absent: PreCheckoutQuery = serde_json::from_str(&format!("{base}}}")).unwrap();
        assert_eq!(absent.order_info, None);
        assert_eq!(serde_json::to_string(&absent).unwrap(), format!("{base}}}"));

        let empty: PreCheckoutQuery =
            serde_json::from_str(&format!(r#"{base},"order_info":{{}}}} "#)).unwrap();
        assert_eq!(empty.order_info, Some(OrderInfo::default()));
        assert!(serde_json::to_string(&empty).unwrap().contains(r#""order_info":{}"#));

        let populated: PreCheckoutQuery = serde_json::from_str(&format!(
            r#"{base},"order_info":{{"name":"Ann","email":"a@example.com"}}}}"#
        ))
        .unwrap();
        let info = populated.order_info.expect("populated order info");
        assert_eq!(info.name.as_deref(), Some("Ann"));
        assert_eq!(info.email.as_deref(), Some("a@example.com"));
    }
}
