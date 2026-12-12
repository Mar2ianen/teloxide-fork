use crate::types::{Chat, Message, MessageEntity, ParseMode, User};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

// Yes, it's really an i32. See: https://t.me/teloxide_dev/78461
/// Unique identifier of the task.
#[derive(Clone, Copy)]
#[derive(Debug, derive_more::Display)]
#[derive(PartialEq, Eq, PartialOrd, Ord, Hash)]
#[derive(Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct ChecklistTaskId(pub i32);

/// Describes a task in a checklist.
///
/// # Migrating struct literals
///
/// Initialize [`completed_by_chat`](Self::completed_by_chat) to `None` if no
/// chat completed the task. JSON objects can still omit the field.
///
/// ```
/// use teloxide_core::types::{ChecklistTask, ChecklistTaskId};
///
/// let task = ChecklistTask {
///     id: ChecklistTaskId(1),
///     text: "Check the logs".into(),
///     text_entities: None,
///     completed_by_user: None,
///     completed_by_chat: None,
///     completion_date: None,
/// };
/// assert!(!task.is_completed());
/// ```
///
/// Omitting the new field from a Rust struct literal is a compile-time error:
///
/// ```compile_fail,E0063
/// use teloxide_core::types::{ChecklistTask, ChecklistTaskId};
///
/// let _ = ChecklistTask {
///     id: ChecklistTaskId(1),
///     text: "Check the logs".into(),
///     text_entities: None,
///     completed_by_user: None,
///     completion_date: None,
/// };
/// ```
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug)]
#[derive(PartialEq, Eq, Hash)]
#[derive(Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ChecklistTask {
    /// Unique identifier of the task
    pub id: ChecklistTaskId,

    /// Text of the task
    pub text: String,

    /// Special entities that appear in the task text
    pub text_entities: Option<Vec<MessageEntity>>,

    /// User that completed the task; omitted if the task wasn't completed by a
    /// user
    pub completed_by_user: Option<User>,

    /// Chat that completed the task; omitted if the task wasn't completed by a
    /// chat
    pub completed_by_chat: Option<Box<Chat>>,

    /// Point in time (Unix timestamp) when the task was completed; 0 if the
    /// task wasn't completed
    #[serde(default, with = "crate::types::serde_opt_date_from_unix_timestamp")]
    #[cfg_attr(test, schemars(with = "Option<i64>"))]
    pub completion_date: Option<DateTime<Utc>>,
}

impl ChecklistTask {
    pub fn is_completed(&self) -> bool {
        match self.completion_date {
            Some(completion_date) => completion_date.timestamp() > 0,
            None => false,
        }
    }
}

/// Describes a checklist.
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug)]
#[derive(PartialEq, Eq, Hash)]
#[derive(Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Checklist {
    /// Title of the checklist
    pub title: String,

    /// Special entities that appear in the checklist title
    pub title_entities: Option<Vec<MessageEntity>>,

    /// List of tasks in the checklist
    pub tasks: Vec<ChecklistTask>,

    /// `true`, if users other than the creator of the list can add tasks to the
    /// list
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub others_can_add_tasks: bool,

    /// `true`, if users other than the creator of the list can mark tasks as
    /// done or not done
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub others_can_mark_tasks_as_done: bool,
}

/// Describes a task to add to a checklist.
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug)]
#[derive(PartialEq, Eq, Hash)]
#[derive(Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputChecklistTask {
    /// Unique identifier of the task; must be positive and unique among all
    /// task identifiers currently present in the checklist
    pub id: ChecklistTaskId,

    /// Text of the task; 1-100 characters after entities parsing
    pub text: String,

    /// Mode for parsing entities in the text. See [formatting options] for more
    /// details.
    ///
    /// [formatting options]: https://core.telegram.org/bots/api#formatting-options
    pub parse_mode: Option<ParseMode>,

    /// List of special entities that appear in the text, which can be specified
    /// instead of parse_mode. Currently, only _bold_, _italic_, _underline_,
    /// _strikethrough_, _spoiler_, and _custom_emoji_ entities are allowed
    pub text_entities: Option<Vec<MessageEntity>>,
}

/// Describes a checklist to create.
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug)]
#[derive(PartialEq, Eq, Hash)]
#[derive(Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputChecklist {
    /// Title of the checklist; 1-255 characters after entities parsing
    pub title: String,

    /// Mode for parsing entities in the title. See [formatting options] for
    /// more details.
    ///
    /// [formatting options]: https://core.telegram.org/bots/api#formatting-options
    pub parse_mode: Option<ParseMode>,

    /// List of special entities that appear in the title, which can be
    /// specified instead of parse_mode. Currently, only _bold_, _italic_,
    /// _underline_, _strikethrough_, _spoiler_, and _custom_emoji_ entities
    /// are allowed
    pub title_entities: Option<Vec<MessageEntity>>,

    /// List of 1-30 tasks in the checklist
    pub tasks: Vec<InputChecklistTask>,

    /// Pass `true` if other users can add tasks to the checklist
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub others_can_add_tasks: bool,

    /// Pass `true` if other users can mark tasks as done or not done in the
    /// checklist
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub others_can_mark_tasks_as_done: bool,
}

/// Describes a service message about checklist tasks marked as done or not
/// done.
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq)]
#[derive(Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ChecklistTasksDone {
    /// Message containing the checklist whose tasks were marked as done or not
    /// done. Note that the Message object in this field will not contain the
    /// reply_to_message field even if it itself is a reply
    pub checklist_message: Option<Box<Message>>,

    /// Identifiers of the tasks that were marked as done
    pub marked_as_done_task_ids: Option<Vec<ChecklistTaskId>>,

    /// Identifiers of the tasks that were marked as not done
    pub marked_as_not_done_task_ids: Option<Vec<ChecklistTaskId>>,
}

/// Describes a service message about tasks added to a checklist.
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq)]
#[derive(Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ChecklistTasksAdded {
    /// Message containing the checklist to which the tasks were added. Note
    /// that the Message object in this field will not contain the
    /// reply_to_message field even if it itself is a reply
    pub checklist_message: Option<Box<Message>>,

    /// List of tasks added to the checklist
    pub tasks: Vec<ChecklistTask>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(wire: &str) -> ChecklistTask {
        serde_json::from_str(wire).unwrap()
    }

    #[test]
    fn completed_by_chat_survives_json_round_trip() {
        let wire = r#"{"id":1,"text":"t","completed_by_chat":{"id":-100123,"title":"chan","type":"channel"},"completion_date":1700000000}"#;
        let task = task(wire);
        let chat = task.completed_by_chat.as_ref().expect("chat actor preserved");
        assert_eq!(chat.id.0, -100123);
        assert!(task.is_completed());
        assert_eq!(serde_json::to_string(&task).unwrap(), wire);
    }

    #[test]
    fn completion_actors_and_date() {
        let none = task(r#"{"id":1,"text":"t"}"#);
        assert!(none.completed_by_user.is_none());
        assert!(none.completed_by_chat.is_none());
        assert!(!none.is_completed());
        assert_eq!(serde_json::to_string(&none).unwrap(), r#"{"id":1,"text":"t"}"#);

        let by_user = task(
            r#"{"id":1,"text":"t","completed_by_user":{"id":7,"is_bot":false,"first_name":"Ann"},"completion_date":1700000000}"#,
        );
        assert!(by_user.completed_by_user.is_some());
        assert!(by_user.completed_by_chat.is_none());
        assert!(by_user.is_completed());

        let zero_date = task(
            r#"{"id":1,"text":"t","completed_by_chat":{"id":-100123,"type":"channel","title":"chan"},"completion_date":0}"#,
        );
        assert!(zero_date.completed_by_chat.is_some());
        assert!(!zero_date.is_completed());
    }

    #[test]
    fn nested_checklist_and_tasks_added_preserve_completed_by_chat() {
        let checklist: Checklist = serde_json::from_str(
            r#"{"title":"list","tasks":[{"id":1,"text":"t","completed_by_chat":{"id":-100123,"type":"channel","title":"chan"},"completion_date":1700000000}]}"#,
        )
        .unwrap();
        assert!(checklist.tasks[0].completed_by_chat.is_some());

        let added: ChecklistTasksAdded = serde_json::from_str(
            r#"{"tasks":[{"id":2,"text":"u","completed_by_chat":{"id":-100123,"type":"channel","title":"chan"}}]}"#,
        )
        .unwrap();
        assert!(added.tasks[0].completed_by_chat.is_some());
    }
}
