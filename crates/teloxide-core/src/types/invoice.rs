use serde::{Deserialize, Serialize};

/// This object contains basic information about an invoice.
///
/// [The official docs](https://core.telegram.org/bots/api#invoice).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Invoice {
    /// Product name.
    pub title: String,

    /// Product description.
    pub description: String,

    /// Unique bot deep-linking parameter that can be used to generate this
    /// invoice.
    pub start_parameter: String,

    /// Three-letter ISO 4217 currency code, see [more on currencies]. Pass
    /// `XTR` for payments in [Telegram Stars].
    ///
    /// [more on currencies]: https://core.telegram.org/bots/payments#supported-currencies
    /// [Telegram Stars]: https://t.me/BotNews/90
    pub currency: String,

    /// Total price in the smallest units of the currency (integer, **not**
    /// float/double). For example, for a price of `US$ 1.45` pass `amount =
    /// 145`. See the exp parameter in [`currencies.json`], it shows the number
    /// of digits past the decimal point for each currency (2 for the
    /// majority of currencies).
    ///
    /// [`currencies.json`]: https://core.telegram.org/bots/payments/currencies.json
    ///
    /// The nonnegative TDLib int53 wire range is validated on read and write.
    ///
    /// An existing `u32` amount no longer assigns directly (E0308):
    ///
    /// ```compile_fail,E0308
    /// # use teloxide_core::types::Invoice;
    /// fn set_legacy_total(invoice: &mut Invoice, cents: u32) {
    ///     invoice.total_amount = cents;
    /// }
    /// ```
    ///
    /// Use a lossless conversion instead:
    ///
    /// ```
    /// # use teloxide_core::types::Invoice;
    /// fn set_legacy_total(invoice: &mut Invoice, cents: u32) {
    ///     invoice.total_amount = u64::from(cents);
    /// }
    /// ```
    #[serde(with = "super::payment_total_wire")]
    #[cfg_attr(test, schemars(with = "u64", range(max = 9_007_199_254_740_991_u64)))]
    pub total_amount: u64,
}
