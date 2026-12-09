use serde::{Deserialize, Serialize};

use crate::types::TelegramTransactionId;

/// This object contains basic information about a refunded payment.
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug)]
#[derive(PartialEq, Eq, Hash)]
#[derive(Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct RefundedPayment {
    /// Three-letter ISO 4217 [currency] code, or “XTR” for payments in
    /// [Telegram Stars]. Currently, always “XTR”.
    ///
    /// [currency]: https://core.telegram.org/bots/payments#supported-currencies
    /// [Telegram Stars]: https://t.me/BotNews/90
    pub currency: String,

    /// Total refunded price in the smallest units of the currency (integer,
    /// **not** float/double). For example, for a price of `US$ 1.45`,
    /// `total_amount = 145`. See the exp parameter in [currencies.json], it
    /// shows the number of digits past the decimal point for each currency
    /// (2 for the majority of currencies).
    ///
    /// [`currencies.json`]: https://core.telegram.org/bots/payments/currencies.json
    pub total_amount: i64,

    /// Bot-specified invoice payload.
    pub invoice_payload: String,

    /// Telegram payment identifier.
    pub telegram_payment_charge_id: TelegramTransactionId,

    /// Provider payment identifier.
    pub provider_payment_charge_id: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn total_amount_above_u32_round_trips() {
        let wire = r#"{"currency":"USD","total_amount":4294967296,"invoice_payload":"p","telegram_payment_charge_id":"tg","provider_payment_charge_id":"prov"}"#;
        let payment: RefundedPayment = serde_json::from_str(wire).unwrap();
        assert_eq!(payment.total_amount, 4_294_967_296);
        assert_eq!(serde_json::to_string(&payment).unwrap(), wire);
    }
}
