use crate::types::{Chat, MessageEntity, PollMedia, ReportedPollType, Seconds, User};

use chrono::{DateTime, Utc};
use derive_more::derive::From;
use serde::{Deserialize, Serialize};

/// Unique poll identifier.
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
pub struct PollId(pub String);

/// This object contains information about a poll.
///
/// [The official docs](https://core.telegram.org/bots/api#poll).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Poll {
    /// Unique poll identifier.
    pub id: PollId,

    /// Poll question, 1-300 characters.
    pub question: String,

    /// Special entities that appear in the question. Currently, only custom
    /// emoji entities are allowed in poll questions
    pub question_entities: Option<Vec<MessageEntity>>,

    /// List of poll options.
    pub options: Vec<PollOption>,

    /// `true`, if the poll is closed.
    pub is_closed: bool,

    /// Total number of users that voted in the poll
    pub total_voter_count: u32,

    /// True, if the poll is anonymous
    pub is_anonymous: bool,

    /// Reported poll type; preserves tags not yet recognized by this library.
    #[serde(rename = "type")]
    pub poll_type: ReportedPollType,

    /// True, if the poll allows multiple answers
    pub allows_multiple_answers: bool,

    /// True, if the poll allows to change the chosen answer options.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allows_revoting: bool,

    /// True, if voting is limited to users who have been members of the chat
    /// where the poll was originally sent for more than 24 hours.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub members_only: bool,

    /// Two-letter ISO 3166-1 alpha-2 country codes indicating the countries
    /// from which users can vote.
    pub country_codes: Option<Vec<String>>,

    /// 0-based identifier of the correct answer option. Available only for
    /// polls in the quiz mode, which are closed, or was sent (not
    /// forwarded) by the bot or to the private chat with the bot.
    pub correct_option_id: Option<u8>,

    /// 0-based identifiers of the correct answer options.
    pub correct_option_ids: Option<Vec<u8>>,

    /// Text that is shown when a user chooses an incorrect answer or taps on
    /// the lamp icon in a quiz-style poll, 0-200 characters.
    pub explanation: Option<String>,

    /// Special entities like usernames, URLs, bot commands, etc. that appear in
    /// the explanation.
    pub explanation_entities: Option<Vec<MessageEntity>>,

    /// Media added to the quiz explanation.
    pub explanation_media: Option<Box<PollMedia>>,

    /// Description of the poll.
    pub description: Option<String>,

    /// Special entities that appear in the description.
    pub description_entities: Option<Vec<MessageEntity>>,

    /// Media added to the poll description.
    pub media: Option<Box<PollMedia>>,

    /// Amount of time in seconds the poll will be active after creation.
    pub open_period: Option<Seconds>,

    /// Point in time when the poll will be automatically closed.
    #[serde(default, with = "crate::types::serde_opt_date_from_unix_timestamp")]
    #[cfg_attr(test, schemars(with = "Option<i64>"))]
    pub close_date: Option<DateTime<Utc>>,
}

/// This object contains information about one answer option in a poll.
///
/// [The official docs](https://core.telegram.org/bots/api#polloption).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct PollOption {
    /// Option text, 1-100 characters.
    pub text: String,

    /// Special entities that appear in the option text. Currently, only custom
    /// emoji entities are allowed in poll option texts
    pub text_entities: Option<Vec<MessageEntity>>,

    /// Number of users that voted for this option.
    pub voter_count: u32,

    /// Unique identifier of the option, persistent on option addition and
    /// deletion.
    pub persistent_id: String,

    /// Media added to the poll option.
    pub media: Option<Box<PollMedia>>,

    /// User who added the option.
    pub added_by_user: Option<User>,

    /// Chat that added the option.
    pub added_by_chat: Option<Box<Chat>>,

    /// Point in time when the option was added.
    #[serde(default, with = "crate::types::serde_opt_date_from_unix_timestamp")]
    #[cfg_attr(test, schemars(with = "Option<i64>"))]
    pub addition_date: Option<DateTime<Utc>>,
}

impl Poll {
    /// Returns all users that are "contained" in this `Poll`
    /// structure.
    ///
    /// This might be useful to track information about users.
    ///
    /// Note that this function can return duplicate users.
    ///
    /// Users are yielded in field order: `question_entities`, then for
    /// each option its `text_entities` followed by `added_by_user`, then
    /// `explanation_entities`, then `description_entities`. Only users
    /// carried by text-mention entities or option authors are yielded.
    /// The `added_by_chat` field identifies a chat, not a user.
    pub fn mentioned_users(&self) -> impl Iterator<Item = &User> {
        use crate::util::{flatten, mentioned_users_from_entities};

        flatten(self.question_entities.as_deref().map(mentioned_users_from_entities))
            .chain(self.options.iter().flat_map(|option| {
                flatten(option.text_entities.as_deref().map(mentioned_users_from_entities))
                    .chain(option.added_by_user.as_ref())
            }))
            .chain(flatten(self.explanation_entities.as_deref().map(mentioned_users_from_entities)))
            .chain(flatten(self.description_entities.as_deref().map(mentioned_users_from_entities)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserialize() {
        let data = r#"
        {
            "allows_multiple_answers": false,
            "id": "5377643193141559299",
            "is_anonymous": true,
            "is_closed": false,
            "options": [
                {
                    "text": "1",
                    "persistent_id": "pid",
                    "voter_count": 1
                },
                {
                    "text": "2",
                    "persistent_id": "pid",
                    "voter_count": 0
                },
                {
                    "text": "3",
                    "persistent_id": "pid",
                    "voter_count": 0
                },
                {
                    "text": "4",
                    "persistent_id": "pid",
                    "voter_count": 0
                },
                {
                    "text": "5",
                    "persistent_id": "pid",
                    "voter_count": 0
                }
            ],
            "question": "Rate me from 1 to 5.",
            "total_voter_count": 1,
            "type": "regular"
        }
        "#;
        serde_json::from_str::<Poll>(data).unwrap();
    }
    fn poll_json() -> serde_json::Value {
        let user = |id: i64| serde_json::json!({ "id": id, "is_bot": false, "first_name": "U" });
        let mention = |id: i64| {
            serde_json::json!({
                "type": "text_mention", "offset": 0, "length": 1, "user": user(id)
            })
        };
        serde_json::json!({
            "id": "42",
            "question": "q",
            "question_entities": [mention(11)],
            "options": [
                {
                    "text": "a",
                    "persistent_id": "pid",
                    "text_entities": [mention(21)],
                    "voter_count": 0,
                    "added_by_user": user(22)
                },
                {
                    "text": "b",
                    "persistent_id": "pid",
                    "voter_count": 0,
                    "added_by_user": user(22)
                },
                {
                    "text": "c",
                    "persistent_id": "pid",
                    "text_entities": [
                        { "type": "custom_emoji", "offset": 0, "length": 1, "custom_emoji_id": "7" }
                    ],
                    "voter_count": 0,
                    "added_by_chat": { "id": -1001234567890_i64, "type": "channel" }
                }
            ],
            "is_closed": false,
            "total_voter_count": 0,
            "is_anonymous": false,
            "type": "regular",
            "allows_multiple_answers": false,
            "explanation": "e",
            "explanation_entities": [mention(31)],
            "description": "d",
            "description_entities": [mention(41)]
        })
    }

    #[test]
    fn mentioned_users_includes_option_authors_and_all_entity_paths() {
        use crate::types::UserId;

        let poll: Poll = serde_json::from_value(poll_json()).unwrap();
        let ids: Vec<_> = poll.mentioned_users().map(|user| user.id).collect();
        // Field order: question entities, per-option text entities then
        // author (duplicate author preserved), explanation, description.
        // The custom-emoji-only option contributes nothing.
        assert_eq!(ids, [UserId(11), UserId(21), UserId(22), UserId(22), UserId(31), UserId(41)]);
    }

    #[test]
    fn mentioned_users_empty_when_no_authors_or_entities() {
        let poll: Poll = serde_json::from_value(serde_json::json!({
            "id": "1",
            "question": "q",
            "options": [{ "text": "a", "persistent_id": "pid", "voter_count": 0 }],
            "is_closed": false,
            "total_voter_count": 0,
            "is_anonymous": true,
            "type": "regular",
            "allows_multiple_answers": false
        }))
        .unwrap();
        assert_eq!(poll.mentioned_users().count(), 0);
    }

    #[test]
    fn mentioned_users_match_through_message_and_update() {
        use crate::types::{Update, UserId};

        let expected = [UserId(11), UserId(21), UserId(22), UserId(22), UserId(31), UserId(41)];

        let message_json = serde_json::json!({
            "message_id": 1,
            "date": 1700000000,
            "chat": { "id": 5, "type": "private", "first_name": "Chat" },
            "poll": poll_json()
        });
        let message: crate::types::Message = serde_json::from_value(message_json.clone()).unwrap();
        let message_ids: Vec<_> = message.mentioned_users().map(|user| user.id).collect();
        assert_eq!(message_ids, expected);

        let update: Update = serde_json::from_value(serde_json::json!({
            "update_id": 9,
            "message": message_json
        }))
        .unwrap();
        let update_ids: Vec<_> = update.mentioned_users().map(|user| user.id).collect();
        assert_eq!(update_ids, expected);
        let poll_update: Update = serde_json::from_value(serde_json::json!({
            "update_id": 10,
            "poll": poll_json()
        }))
        .unwrap();
        let poll_ids: Vec<_> = poll_update.mentioned_users().map(|user| user.id).collect();
        assert_eq!(poll_ids, expected);
    }
}
