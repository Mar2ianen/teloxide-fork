use serde::{de, Deserialize, Deserializer, Serialize, Serializer};

use super::inaccessible_message_policy;
use crate::types::{Chat, MessageId};

/// This object describes a message that was deleted or is otherwise
/// inaccessible to the bot.
///
/// Older archives may omit the `date` discriminator. If present, it must be
/// the integer zero; serialization always writes it.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InaccessibleMessage {
    /// Chat the message belonged to
    pub chat: Chat,
    /// Unique message identifier inside the chat
    #[cfg_attr(test, serde(flatten))]
    pub message_id: MessageId,
}

impl<'de> Deserialize<'de> for InaccessibleMessage {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct Wire {
            chat: Chat,
            #[serde(flatten)]
            message_id: MessageId,
            #[serde(default, deserialize_with = "deserialize_inaccessible_date")]
            date: (),
        }

        let Wire { chat, message_id, date: () } = Wire::deserialize(deserializer)?;
        Ok(Self { chat, message_id })
    }
}

fn deserialize_inaccessible_date<'de, D>(deserializer: D) -> Result<(), D::Error>
where
    D: Deserializer<'de>,
{
    let date = i64::deserialize(deserializer)?;
    if inaccessible_message_policy::is_inaccessible(date) {
        Ok(())
    } else {
        Err(de::Error::custom("inaccessible message date must be zero"))
    }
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
}
