use std::fmt;

use serde::{de, Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::types::{
    Animation, Audio, Chat, Checklist, Contact, Dice, Document, Game, Giveaway, GiveawayWinners,
    Invoice, LinkPreviewOptions, LivePhoto, Location, MessageId, MessageOrigin, PaidMediaInfo,
    PhotoSize, Poll, Sticker, Story, UniqueJsonValue, Venue, Video, VideoNote, Voice, Widget,
};

/// This object contains information about a message that is being replied to,
/// which may come from another chat or forum topic.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ExternalReplyInfo {
    /// Origin of the message replied to by the given message.
    pub origin: MessageOrigin,
    /// Chat the original message belongs to. Available only if the chat is a
    /// supergroup or a channel.
    pub chat: Option<Box<Chat>>,
    /// Unique message identifier inside the original chat. Available only if
    /// the original chat is a supergroup or a channel.
    #[serde(serialize_with = "crate::types::option_msg_id_as_int::serialize")]
    #[cfg_attr(test, schemars(with = "Option<i32>"))]
    pub message_id: Option<MessageId>,
    /// Options used for link preview generation for the original message, if it
    /// is a text message.
    pub link_preview_options: Option<LinkPreviewOptions>,
    /// _true_, if the message media is covered by a spoiler animation.
    #[serde(default)]
    pub has_media_spoiler: bool,

    /// Recognized reply content, if Telegram supplies one of these fields.
    /// A metadata-only reply or a reply with only unrecognized fields has no
    /// recognized content. Malformed recognized fields produce a decode error.
    /// Legacy dual fields are accepted only when they describe the same
    /// location or file; serialization then emits only the specific kind.
    ///
    /// The old required-kind assignment no longer compiles:
    ///
    /// ```compile_fail,E0308
    /// use teloxide_core::types::{ExternalReplyInfo, ExternalReplyInfoKind};
    /// fn content(reply: &ExternalReplyInfo) -> &ExternalReplyInfoKind {
    ///     &reply.kind
    /// }
    /// ```
    ///
    /// Handle the optional kind without dropping retained extension fields:
    ///
    /// ```
    /// use teloxide_core::types::{ExternalReplyInfo, ExternalReplyInfoKind};
    /// fn content(reply: &ExternalReplyInfo) -> Option<&ExternalReplyInfoKind> {
    ///     reply.kind.as_ref()
    /// }
    /// ```
    #[serde(flatten)]
    #[cfg_attr(test, schemars(schema_with = "external_reply_content_schema"))]
    pub kind: Option<ExternalReplyInfoKind>,

    /// Unrecognized top-level fields, including when recognized content exists.
    #[serde(flatten)]
    #[cfg_attr(test, schemars(skip))]
    pub api_kwargs: ExternalReplyInfoApiKwargs,
}

/// Opaque additional fields preserved as JSON values, not original bytes.
/// They may be metadata or content; the reply has no separate discriminator.
/// Only decoded unrecognized fields are stored here, so they cannot override
/// typed fields when serializing. Debug output reveals only the field count.
#[derive(Clone, Default, PartialEq, Serialize)]
#[serde(transparent)]
pub struct ExternalReplyInfoApiKwargs(Map<String, Value>);

impl ExternalReplyInfoApiKwargs {
    /// Returns the preserved, read-only top-level fields.
    #[must_use]
    pub fn as_map(&self) -> &Map<String, Value> {
        &self.0
    }
}

impl fmt::Debug for ExternalReplyInfoApiKwargs {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExternalReplyInfoApiKwargs")
            .field("field_count", &self.0.len())
            .finish()
    }
}

impl<'de> Deserialize<'de> for ExternalReplyInfo {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct ReplyMap;

        impl<'de> de::Visitor<'de> for ReplyMap {
            type Value = ExternalReplyInfo;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an external reply object")
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: de::MapAccess<'de>,
            {
                let mut seen = std::collections::HashSet::new();
                let mut fields = Map::new();
                // The typed identifier is decoded before any `Value` buffering:
                // an object shaped like serde_json's arbitrary-precision number
                // marker must stay an object here and be rejected by `i32`.
                let mut message_id = None;

                while let Some(key) = map.next_key::<String>()? {
                    if !seen.insert(key.clone()) {
                        return Err(de::Error::custom("duplicate decoded JSON object key"));
                    }
                    if key == "message_id" {
                        message_id = map.next_value::<Option<i32>>()?.map(MessageId);
                    } else {
                        let UniqueJsonValue(value) = map.next_value::<UniqueJsonValue>()?;
                        fields.insert(key, value);
                    }
                }

                let origin = take::<_, A::Error>(&mut fields, "origin")?
                    .ok_or_else(|| de::Error::missing_field("origin"))?;
                let chat = take(&mut fields, "chat")?.flatten();
                let link_preview_options = take(&mut fields, "link_preview_options")?.flatten();
                let has_media_spoiler = take(&mut fields, "has_media_spoiler")?.unwrap_or_default();
                check_reply_companions::<A::Error>(&fields)?;
                let kind = ExternalReplyInfoKind::take_from(&mut fields)?;

                Ok(ExternalReplyInfo {
                    origin,
                    chat,
                    message_id,
                    link_preview_options,
                    has_media_spoiler,
                    kind,
                    api_kwargs: ExternalReplyInfoApiKwargs(fields),
                })
            }
        }

        deserializer.deserialize_map(ReplyMap)
    }
}

fn take<T, E>(fields: &mut Map<String, Value>, key: &'static str) -> Result<Option<T>, E>
where
    T: de::DeserializeOwned,
    E: de::Error,
{
    fields
        .remove(key)
        .map(|value| {
            serde_json::from_value(value)
                .map_err(|error| E::custom(format_args!("external reply {key}: {error}")))
        })
        .transpose()
}

macro_rules! reply_content {
    ($($key:literal => $variant:ident($payload:ty)),* $(,)?) => {
        /// Recognized content of a message referred to by an external reply.
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[cfg_attr(test, derive(schemars::JsonSchema))]
        #[allow(clippy::large_enum_variant)]
        pub enum ExternalReplyInfoKind {
            $(#[serde(rename = $key)] $variant($payload)),*
        }

        impl ExternalReplyInfoKind {
            fn take_from<E>(fields: &mut Map<String, Value>) -> Result<Option<Self>, E>
            where
                E: de::Error,
            {
                let mut selected = None;
                $(
                    if let Some(value) = take(fields, $key)? {
                        match &selected {
                            None => selected = Some((Self::$variant(value), $key)),
                            // Preserve precedence for historical dual keys; both
                            // payloads must decode, regardless of map key order.
                            Some((_, first)) if reply_content_group(first) == reply_content_group($key) => {}
                            Some((_, first)) => return Err(E::custom(format_args!(
                                "conflicting external reply content fields `{first}` and `{}`", $key
                            ))),
                        }
                    }
                )*
                Ok(selected.map(|(kind, _)| kind))
            }
        }

        // An optional flattened enum's derived schema still requires one
        // alternative. Model optional content and the two companion groups
        // explicitly, using the same keys and payload types as the decoder.
        #[cfg(test)]
        fn external_reply_content_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
            use serde_json::json;

            let mut groups = std::collections::BTreeMap::<_, Map<String, Value>>::new();
            $(
                groups.entry(reply_content_group($key)).or_default()
                    .insert($key.to_owned(), json!(generator.subschema_for::<$payload>()));
            )*

            let mut presence = Vec::new();
            let mut alternatives = Vec::new();
            for properties in groups.into_values() {
                let key_present: Vec<_> =
                    properties.keys().map(|key| json!({"required": [key]})).collect();
                let present = json!({"anyOf": key_present});
                alternatives.push(json!({
                    "type": "object",
                    "properties": properties,
                    "allOf": [present],
                }));
                presence.push(present);
            }
            let empty = json!({"not": {"anyOf": presence}});
            alternatives.push(json!({"type": "object", "allOf": [empty]}));
            presence.push(empty);
            // Count present groups independently of payload validity; a valid
            // branch must not mask a malformed key from another branch.
            schemars::json_schema!({
                "oneOf": alternatives,
                "allOf": [{
                    "description": "At most one content group. Companion fields must represent the same data.",
                    "oneOf": presence,
                }],
            })
        }
    };
}

// These are compatibility groups, not wire names: the first field in each
// group is the canonical one when both fields are present.
fn reply_content_group(key: &str) -> &str {
    match key {
        "document" => "animation",
        "location" => "venue",
        _ => key,
    }
}

// These three fields are f64 in Location. Compare them in the same domain as
// the decoder (e.g. 1 and 1.0), without relaxing equality of unknown fields.
fn same_reply_location(left: &Value, right: &Value) -> bool {
    left.as_object().zip(right.as_object()).is_some_and(|(left, right)| {
        left.len() == right.len()
            && left.iter().all(|(key, value)| {
                right.get(key).is_some_and(|other| {
                    value == other
                        || (matches!(
                            key.as_str(),
                            "latitude" | "longitude" | "horizontal_accuracy"
                        ) && value.as_f64().zip(other.as_f64()).is_some_and(|(a, b)| a == b))
                })
            })
    })
}

// The ordinary Message writer renders each alias from the same source
// object. The external-reply writer does not emit aliases. Accept consistent
// historical pairs without silently discarding data from a different object.
fn check_reply_companions<E>(fields: &Map<String, Value>) -> Result<(), E>
where
    E: de::Error,
{
    if let (Some(venue), Some(location)) = (fields.get("venue"), fields.get("location")) {
        if !venue.get("location").is_some_and(|nested| same_reply_location(nested, location)) {
            return Err(E::custom("external reply venue and location disagree"));
        }
    }

    if let (Some(animation), Some(document)) = (fields.get("animation"), fields.get("document")) {
        let same_common_properties =
            animation.as_object().zip(document.as_object()).is_some_and(|(animation, document)| {
                let is_common = |key: &str| !matches!(key, "duration" | "width" | "height");
                animation
                    .iter()
                    .filter(|(key, _)| is_common(key))
                    .all(|(key, value)| document.get(key) == Some(value))
                    && document.keys().all(|key| is_common(key) && animation.contains_key(key))
            });
        if !same_common_properties {
            return Err(E::custom("external reply animation and document disagree"));
        }
    }

    Ok(())
}

// The pinned external-reply writer emits venue OR location, animation OR
// document. Accept these two historical companion pairs with the more
// specific object taking precedence, not arbitrary conflicting content.
reply_content! {
    "animation" => Animation(Animation),
    "audio" => Audio(Audio),
    "contact" => Contact(Contact),
    "dice" => Dice(Dice),
    "document" => Document(Document),
    "paid_media" => PaidMedia(PaidMediaInfo),
    "game" => Game(Game),
    "venue" => Venue(Venue),
    "location" => Location(Location),
    "photo" => Photo(Vec<PhotoSize>),
    "live_photo" => LivePhoto(LivePhoto),
    "poll" => Poll(Poll),
    "checklist" => Checklist(Checklist),
    "sticker" => Sticker(Sticker),
    "story" => Story(Story),
    "giveaway" => Giveaway(Giveaway),
    "giveaway_winners" => GiveawayWinners(GiveawayWinners),
    "video" => Video(Video),
    "video_note" => VideoNote(VideoNote),
    "voice" => Voice(Voice),
    "invoice" => Invoice(Invoice),
    "widget" => Widget(Widget),
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn schema_does_not_require_a_content_key_and_models_companion_groups() {
        let schema = serde_json::to_value(schemars::schema_for!(ExternalReplyInfo)).unwrap();
        assert_eq!(schema["required"], json!(["origin"]));
        assert!(schema["properties"].get("origin").is_some());
        let alternatives = schema["oneOf"].as_array().unwrap();
        for key in ["location", "venue", "animation", "document", "widget"] {
            assert!(
                alternatives.iter().any(|branch| branch["properties"].get(key).is_some()),
                "{key}"
            );
        }
        let choices = schema["allOf"][0]["oneOf"].as_array().unwrap();
        for pair in [["venue", "location"], ["animation", "document"]] {
            assert!(choices.iter().any(|choice| {
                choice["anyOf"].as_array().is_some_and(|members| {
                    members.len() == pair.len()
                        && pair.iter().all(|key| members.contains(&json!({"required": [key]})))
                })
            }));
        }
        let (empty, known) = choices.split_last().unwrap();
        assert_eq!(empty, &json!({"not": {"anyOf": known}}));
        assert_ne!(schema["additionalProperties"], false);
    }
}
