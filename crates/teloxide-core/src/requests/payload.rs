use std::time::Duration;

use super::validation::RequestValidationError;

/// Payload of a request.
///
/// Simply speaking, structures implementing this trait represent arguments of
/// a Telegram bot API method.
///
/// Also, this trait provides some additional information needed to send a
/// request to Telegram.
#[cfg_attr(all(any(docsrs, dep_docsrs), feature = "nightly"), doc(notable_trait))]
pub trait Payload {
    /// The return type of a Telegram method.
    ///
    /// Note: it should not include `Result` wrappers (e.g. it should be simply
    /// [`Message`], [`True`] or something else).
    ///
    /// [`Message`]: crate::types::Message
    /// [`True`]: crate::types::True
    type Output;

    /// Name of a Telegram method.
    ///
    /// It is case insensitive, though must not include underscores. (e.g.
    /// `GetMe`, `GETME`, `getme`, `getMe` are ok, but `get_me` is not ok).
    ///
    /// For generated payloads this is derived from the Rust type name
    /// and is kept for compatibility; the canonical wire identity used
    /// by the transports is [`Payload::WIRE_NAME`].
    const NAME: &'static str;

    /// Canonical Telegram wire method name for this payload.
    ///
    /// Generated payloads set this explicitly from the schema — in
    /// particular inline variants (e.g. `EditMessageTextInline`) whose
    /// wire method (`EditMessageText`) differs from the type-derived
    /// [`Payload::NAME`]. The default keeps `NAME`, preserving behavior
    /// for downstream custom payloads; a custom payload whose wire
    /// method differs from its `NAME` should override this.
    const WIRE_NAME: &'static str = Self::NAME;

    /// If this payload may take long time to execute (e.g. [`GetUpdates`] with
    /// big `timeout`), the **minimum** timeout that should be used.
    ///
    /// [`GetUpdates`]: crate::payloads::GetUpdates
    fn timeout_hint(&self) -> Option<Duration> {
        None
    }

    /// Validates this payload before it is serialized and dispatched.
    ///
    /// Generated payloads use this default unless their schema declares a
    /// handwritten validation hook.
    fn validate(&self) -> Result<(), RequestValidationError> {
        Ok(())
    }
}
