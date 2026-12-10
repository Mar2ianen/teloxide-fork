use serde::{de, Deserialize, Deserializer, Serialize, Serializer};

use super::inaccessible_message_policy;
use crate::types::{Chat, MessageId};

/// This object describes a message that was deleted or is otherwise
/// inaccessible to the bot.
///
/// Direct decoding follows the zero-date contract: a present `date` must
/// be exactly `0` (the [policy
/// constant][inaccessible_message_policy::INACCESSIBLE_DATE]), while a missing
/// `date` is accepted for compatibility with payloads serialized before the
/// discriminator was emitted. Nonzero, non-integer, or duplicate `date` values
/// are rejected.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(from = "InaccessibleMessageWireOwned")]
pub struct InaccessibleMessage {
    /// Chat the message belonged to
    pub chat: Chat,
    /// Unique message identifier inside the chat
    #[serde(flatten)]
    pub message_id: MessageId,
}

/// Constant `date` discriminator required by the Bot API wire format.
#[derive(Serialize)]
struct InaccessibleMessageWire<'a> {
    chat: &'a Chat,
    #[serde(flatten)]
    message_id: MessageId,
    date: i64,
}

impl Serialize for InaccessibleMessage {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        InaccessibleMessageWire {
            chat: &self.chat,
            message_id: self.message_id,
            date: inaccessible_message_policy::INACCESSIBLE_DATE,
        }
        .serialize(serializer)
    }
}

/// The constant `date` discriminator on the wire: only `0` is valid.
/// The `#[serde(default)]` sentinel for an absent field is also zero, so
/// an explicit `null` stays distinguishable from a missing date (null is
/// rejected by the visitor below, missing uses the default).
/// The wrapped value is validation-only (always the policy constant);
/// conversion to `InaccessibleMessage` discards it.
#[allow(dead_code)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
struct ZeroDate(i64);

const fn missing_zero_date() -> ZeroDate {
    ZeroDate(inaccessible_message_policy::INACCESSIBLE_DATE)
}

impl<'de> Deserialize<'de> for ZeroDate {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct ZeroDateVisitor;

        impl<'de> de::Visitor<'de> for ZeroDateVisitor {
            type Value = ZeroDate;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("the constant inaccessible-message date 0")
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
                if value == inaccessible_message_policy::INACCESSIBLE_DATE {
                    Ok(ZeroDate(value))
                } else {
                    Err(de::Error::invalid_value(
                        de::Unexpected::Signed(value),
                        &"the constant inaccessible-message date 0",
                    ))
                }
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
                if value == 0 {
                    Ok(ZeroDate(0))
                } else {
                    Err(de::Error::invalid_value(
                        de::Unexpected::Unsigned(value),
                        &"the constant inaccessible-message date 0",
                    ))
                }
            }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Err(de::Error::invalid_type(
                    de::Unexpected::Option,
                    &"the constant inaccessible-message date 0",
                ))
            }

            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Err(de::Error::invalid_type(
                    de::Unexpected::Unit,
                    &"the constant inaccessible-message date 0",
                ))
            }
        }

        deserializer.deserialize_any(ZeroDateVisitor)
    }
}

/// Owned wire shape for direct decoding. `date` defaults to `Missing`
/// (payloads serialized before the discriminator was emitted carry no
/// `date`); when present it must be the constant zero (see `ZeroDate`).
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
struct InaccessibleMessageWireOwned {
    chat: Chat,
    #[serde(flatten)]
    message_id: MessageId,
    #[serde(default = "missing_zero_date")]
    date: ZeroDate,
}

impl From<InaccessibleMessageWireOwned> for InaccessibleMessage {
    fn from(wire: InaccessibleMessageWireOwned) -> Self {
        // The discriminator value itself is not stored: presence of this
        // type already denotes an inaccessible message, and `date: 0` is
        // re-emitted on serialization.
        let _ = wire.date;
        Self { chat: wire.chat, message_id: wire.message_id }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    fn inaccessible_json() -> &'static str {
        r#"{
            "chat": {
                "id": 42,
                "first_name": "Вадим Игоревич",
                "last_name": "Сырцев",
                "username": "syrtcevvi",
                "type": "private"
            },
            "message_id": 4,
            "date": 0
        }"#
    }

    #[test]
    fn serialization_emits_the_zero_date_discriminator() {
        let message: InaccessibleMessage = serde_json::from_str(inaccessible_json()).unwrap();
        let encoded = serde_json::to_value(&message).unwrap();

        assert_eq!(encoded["date"], 0);
        assert_eq!(encoded["message_id"], 4);
        assert_eq!(encoded["chat"]["id"], 42);
    }

    #[test]
    fn json_round_trip_preserves_the_message() {
        let message: InaccessibleMessage = serde_json::from_str(inaccessible_json()).unwrap();
        let encoded = serde_json::to_string(&message).unwrap();
        let decoded: InaccessibleMessage = serde_json::from_str(&encoded).unwrap();

        assert_eq!(decoded, message);

        let encoded: Value = serde_json::from_str(&encoded).unwrap();
        assert_eq!(encoded.as_object().unwrap().len(), 3, "unexpected field set {encoded}");
    }
    fn wire(date_field: &str) -> String {
        format!(
            r#"{{"chat":{{"id":42,"type":"private","first_name":"A"}},"message_id":4{date_field}}}"#
        )
    }

    #[test]
    fn direct_decode_enforces_zero_date_contract() {
        // Zero and (for compatibility with payloads serialized before the
        // discriminator was emitted) missing dates decode directly.
        for accepted in [",\"date\":0", ""] {
            let message: InaccessibleMessage =
                serde_json::from_str(&wire(accepted)).unwrap_or_else(|e| panic!("{accepted}: {e}"));
            assert_eq!(message.message_id, MessageId(4), "{accepted}");
        }

        // Nonzero, wrongly-typed, floating-point and duplicate dates are
        // rejected on the direct path.
        for rejected in [
            ",\"date\":999",
            ",\"date\":-1",
            ",\"date\":\"0\"",
            ",\"date\":0.0",
            ",\"date\":0,\"date\":0",
            ",\"date\":null",
        ] {
            assert!(
                serde_json::from_str::<InaccessibleMessage>(&wire(rejected)).is_err(),
                "{rejected}"
            );
        }
    }

    #[test]
    fn direct_decode_cbor_matches_json_contract() {
        for (date, accepted) in [
            (Some(serde_json::json!(0)), true),
            (Some(serde_json::json!(999)), false),
            (None, true),
        ] {
            let mut value = serde_json::json!({
                "chat": {"id": 42, "type": "private", "first_name": "A"},
                "message_id": 4
            });
            if let Some(date) = date {
                value["date"] = date;
            }
            let bytes = serde_cbor::to_vec(&value).unwrap();
            assert_eq!(
                serde_cbor::from_slice::<InaccessibleMessage>(&bytes).is_ok(),
                accepted,
                "{value}"
            );
        }
    }
}
