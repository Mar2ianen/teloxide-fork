use serde::{Deserialize, Serialize};

use crate::types::{Chat, ChatKind, StoryId};

/// This object represents a story.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Story {
    /// Unique identifier for the story in the chat.
    pub id: StoryId,

    /// Chat that posted the story.
    pub chat: Chat,
}

impl Story {
    /// Returns an URL that links to the story with it's id and chat username in
    /// the form of `tg://resolve?domain=<…>&story=<…>`.
    #[must_use]
    pub fn url(&self) -> Option<url::Url> {
        let username = match &self.chat.kind {
            ChatKind::Public(c) => match &c.kind {
                super::PublicChatKind::Channel(c) => c.username.as_ref(),
                super::PublicChatKind::Group => None,
                super::PublicChatKind::Supergroup(g) => g.username.as_ref(),
            },
            ChatKind::Private(c) => c.username.as_ref(),
        };
        // Query pairs are percent-encoded by the URL builder (audit
        // B1-D05): a wire username containing `&` must not forge
        // additional query parameters.
        username.and_then(|username| {
            let mut url = reqwest::Url::parse("tg://resolve").ok()?;
            url.query_pairs_mut()
                .append_pair("domain", username)
                .append_pair("story", &self.id.0.to_string());
            Some(url)
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::types::{
        Chat, ChatId, ChatKind, ChatPublic, PublicChatKind, PublicChatSupergroup, Story, StoryId,
    };

    #[test]
    fn url_works() {
        let story = Story {
            chat: Chat {
                id: ChatId(-1001389841361),
                kind: ChatKind::Public(ChatPublic {
                    title: Some("GNOME".to_owned()),
                    kind: PublicChatKind::Supergroup(PublicChatSupergroup {
                        username: Some("gnome_ru".to_owned()),
                        is_forum: false,
                        is_direct_messages: false,
                    }),
                }),
            },
            id: StoryId(420),
        };

        assert_eq!(story.url().unwrap(), "tg://resolve?domain=gnome_ru&story=420".parse().unwrap());
    }

    #[test]
    fn url_encodes_hostile_username() {
        // Audit B1-D05: `&` in a wire username must not forge a second
        // story= query parameter.
        let story = Story {
            chat: Chat {
                id: ChatId(-1001389841361),
                kind: ChatKind::Public(ChatPublic {
                    title: Some("GNOME".to_owned()),
                    kind: PublicChatKind::Supergroup(PublicChatSupergroup {
                        username: Some("gnome&story=999".to_owned()),
                        is_forum: false,
                        is_direct_messages: false,
                    }),
                }),
            },
            id: StoryId(420),
        };
        let url = story.url().unwrap();
        let pairs: Vec<(String, String)> =
            url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
        assert_eq!(
            pairs,
            vec![
                ("domain".to_owned(), "gnome&story=999".to_owned()),
                ("story".to_owned(), "420".to_owned()),
            ]
        );
    }
}
