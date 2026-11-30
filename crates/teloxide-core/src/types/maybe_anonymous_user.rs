use serde::{Deserialize, Serialize};

use serde::ser::{SerializeMap, Serializer};

use crate::types::{
    wire_policy::{actor_wire_key, select_actor_shape, ActorContext, ActorShape, ActorWireKey},
    Chat, User,
};

/// Represents either [`User`] or anonymous user ([`Chat`]) that acts on behalf
/// of the chat
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum MaybeAnonymousUser {
    User(User),
    Chat(Chat),
}

impl MaybeAnonymousUser {
    #[must_use]
    pub(crate) fn from_options(user: Option<User>, chat: Option<Chat>) -> Option<Self> {
        match select_actor_shape(user.is_some(), chat.is_some()) {
            ActorShape::Missing => None,
            ActorShape::User => user.map(Self::User),
            ActorShape::Chat => chat.map(Self::Chat),
        }
    }

    pub fn is_user(&self) -> bool {
        self.user().is_some()
    }

    pub fn is_chat(&self) -> bool {
        self.chat().is_some()
    }

    #[must_use]
    pub fn chat(&self) -> Option<&Chat> {
        match self {
            Self::Chat(chat) => Some(chat),
            _ => None,
        }
    }

    #[must_use]
    pub fn user(&self) -> Option<&User> {
        match self {
            Self::User(user) => Some(user),
            _ => None,
        }
    }
}

pub(crate) struct MaybeAnonymousUserWire<'a> {
    value: &'a MaybeAnonymousUser,
    context: ActorContext,
}

impl<'a> MaybeAnonymousUserWire<'a> {
    pub(crate) const fn new(value: &'a MaybeAnonymousUser, context: ActorContext) -> Self {
        Self { value, context }
    }
}

impl Serialize for MaybeAnonymousUserWire<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut map = serializer.serialize_map(Some(1))?;
        let key = match actor_wire_key(self.context, self.value.is_chat()) {
            ActorWireKey::User => "user",
            ActorWireKey::VoterChat => "voter_chat",
            ActorWireKey::ActorChat => "actor_chat",
        };
        match self.value {
            MaybeAnonymousUser::User(user) => map.serialize_entry(key, user)?,
            MaybeAnonymousUser::Chat(chat) => map.serialize_entry(key, chat)?,
        }
        map.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_de() {
        let json = r#"{
            "id": 42,
            "is_bot": false,
            "first_name": "blah"
        }"#;

        let user: MaybeAnonymousUser = serde_json::from_str(json).unwrap();

        assert!(user.user().is_some());
    }

    #[test]
    fn chat_de() {
        let json = r#"{
            "id": -1001160242915,
            "title": "a",
            "type": "group"
        }"#;

        let chat: MaybeAnonymousUser = serde_json::from_str(json).unwrap();

        assert!(chat.chat().is_some());
    }
}
