/// The actor shape selected from Telegram's optional `user` and chat fields.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ActorShape {
    Missing,
    User,
    Chat,
}

/// The wire object that supplies an anonymous actor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ActorContext {
    Poll,
    Reaction,
}

/// The JSON key used to encode the actor in its containing object.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ActorWireKey {
    User,
    VoterChat,
    ActorChat,
}

/// Selects chat over user when both documented actor fields are present.
#[must_use]
pub(crate) fn select_actor_shape(user_present: bool, chat_present: bool) -> ActorShape {
    if chat_present {
        ActorShape::Chat
    } else if user_present {
        ActorShape::User
    } else {
        ActorShape::Missing
    }
}

/// Resolves an actor's contextual JSON wrapper key.
#[must_use]
pub(crate) fn actor_wire_key(context: ActorContext, is_chat: bool) -> ActorWireKey {
    if !is_chat {
        ActorWireKey::User
    } else {
        match context {
            ActorContext::Poll => ActorWireKey::VoterChat,
            ActorContext::Reaction => ActorWireKey::ActorChat,
        }
    }
}
