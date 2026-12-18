//! Ordinary service Message lifecycle checks for the Workerd fixture.

use serde_json::{json, Value};
use teloxide::types::{Message, Update, UpdateKind};

pub(crate) fn service_message_lifecycle() -> Result<(), &'static str> {
    for (field, payload) in [
        ("new_chat_title", json!("Lab renamed")),
        ("forum_topic_closed", json!({})),
        ("video_chat_ended", json!({"duration":42})),
    ] {
        let mut message = json!({
            "message_id": 45, "date": 1_700_000_000,
            "chat": {"id": -1_000_000_000_042i64, "type":"supergroup", "title":"Lab"}
        });
        message[field] = payload.clone();
        let as_message = |value: &Value| -> Result<Message, &'static str> {
            let bytes = serde_json::to_vec(value).map_err(|_| field)?;
            serde_json::from_slice(&bytes).map_err(|_| field)
        };
        let original = as_message(&message)?;
        let update: Update =
            serde_json::from_value(json!({"update_id":42,"message":message})).map_err(|_| field)?;
        let UpdateKind::Message(wrapped) = &update.kind else { return Err(field) };
        if wrapped != &original {
            return Err(field);
        }
        let cloned = original.clone();
        drop(original);
        drop(update);
        let wire = serde_json::to_value(&cloned).map_err(|_| field)?;
        if wire.get(field) != Some(&payload) || wire.get("text").is_some() {
            return Err(field);
        }
        let decoded = as_message(&wire)?;
        if decoded != cloned {
            return Err(field);
        }
        drop(decoded);
        drop(cloned);
    }
    Ok(())
}

/// One ordinary child per service wrapper, with distinct typed content.
pub(crate) fn recursive_service_message_lifecycle() -> Result<(), &'static str> {
    use teloxide::types::MessageKind;

    let group = json!({"id":-1_000_000_000_042i64,"type":"supergroup","title":"Lab"});
    let channel = json!({"id":-1_000_000_000_043i64,"type":"channel","title":"Lab news"});
    let private = json!({"id":42,"type":"private","first_name":"F"});
    for (field, child_field, service, chat) in [
        (
            "checklist_tasks_done",
            "checklist_message",
            json!({
                "marked_as_done_task_ids":[1],
                "checklist_message":{"message_id":44,"date":1_699_999_999,"chat":private,
                    "checklist":{"title":"Prep","tasks":[{"id":1,"text":"Pack"}]}}
            }),
            &private,
        ),
        (
            "poll_option_added",
            "poll_message",
            json!({
                "option_persistent_id":"third","option_text":"Train",
                "poll_message":{"message_id":44,"date":1_699_999_999,"chat":group,
                    "poll":{"id":"fixture-poll","question":"How to travel?",
                        "options":[{"text":"Walk","voter_count":0,"persistent_id":"first"},
                                   {"text":"Bike","voter_count":0,"persistent_id":"second"}],
                        "is_closed":false,"total_voter_count":0,"is_anonymous":true,
                        "type":"regular","allows_multiple_answers":false}}
            }),
            &group,
        ),
        (
            "suggested_post_approved",
            "suggested_post_message",
            json!({
                "send_date":1_700_000_010,
                "suggested_post_message":{"message_id":44,"date":1_699_999_999,"chat":channel,
                    "text":"News from the lab"}
            }),
            &channel,
        ),
    ] {
        let mut message = json!({"message_id":45,"date":1_700_000_000,"chat":chat});
        message[field] = service;
        let wire = serde_json::to_string(&message).map_err(|_| field)?;
        let decoded: Message = serde_json::from_str(&wire).map_err(|_| field)?;
        let clone = decoded.clone();
        drop(decoded);
        let value = serde_json::to_value(&clone).map_err(|_| field)?;
        if value[field][child_field]["message_id"] != json!(44) {
            return Err(field);
        }
        let update: Update =
            serde_json::from_value(json!({"update_id":42,"message":value})).map_err(|_| field)?;
        let UpdateKind::Message(round_trip) = &update.kind else { return Err(field) };
        let child = match (&round_trip.kind, field) {
            (MessageKind::ChecklistTasksDone(wrapper), "checklist_tasks_done") => wrapper
                .checklist_tasks_done
                .checklist_message
                .as_deref()
                .filter(|child| child.checklist().is_some_and(|x| x.title == "Prep")),
            (MessageKind::PollOptionAdded(wrapper), "poll_option_added") => wrapper
                .poll_option_added
                .poll_message
                .as_ref()
                .and_then(|x| x.regular_message())
                .filter(|child| child.poll().is_some_and(|x| x.question == "How to travel?")),
            (MessageKind::SuggestedPostApproved(wrapper), "suggested_post_approved") => wrapper
                .suggested_post_approved
                .suggested_post_message
                .as_deref()
                .filter(|child| child.text() == Some("News from the lab")),
            _ => None,
        };
        if !child.is_some_and(|child| child.id.0 == 44 && child.reply_to_message().is_none())
            || round_trip != &clone
        {
            return Err(field);
        }
        drop(update);
        drop(clone);
    }
    Ok(())
}
