use serde_json::{json, Value};
use teloxide_core::{
    payloads::{SendPoll, SendPollSetters},
    types::{ChatId, InputPollOption, Poll, PollType, ReportedPollType, Update, UpdateKind},
};

fn poll() -> Value {
    json!({
        "id": "p",
        "question": "Question?",
        "options": [{"text": "yes", "voter_count": 0, "persistent_id": "yes-1"}],
        "is_closed": false,
        "total_voter_count": 0,
        "is_anonymous": true,
        "type": "future/Quiz-β",
        "allows_multiple_answers": false
    })
}

#[test]
fn incoming_poll_and_update_keep_tag_and_reject_malformed_fields() {
    for (tag, known) in [
        ("regular", Some(PollType::Regular)),
        ("quiz", Some(PollType::Quiz)),
        ("future/Quiz-β", None),
    ] {
        let mut wire = poll();
        wire["type"] = json!(tag);
        let decoded: Poll = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(decoded.poll_type.as_str(), tag);
        assert_eq!(decoded.poll_type.known(), known);
        assert_eq!(serde_json::to_value(&decoded).unwrap(), wire);
        let envelope = json!({"update_id": 41, "poll": wire});
        let update: Update = serde_json::from_value(envelope.clone()).unwrap();
        assert_eq!(update.kind, UpdateKind::Poll(decoded));
        assert_eq!(serde_json::to_value(&update).unwrap(), envelope);
    }

    let mut invalid_tag = poll();
    invalid_tag["type"] = json!({"future": true});
    assert!(serde_json::from_value::<Poll>(invalid_tag.clone()).is_err());
    let update: Update =
        serde_json::from_value(json!({"update_id": 41, "poll": invalid_tag})).unwrap();
    assert!(matches!(update.kind, UpdateKind::Error(_)));

    let mut invalid_quiz = poll();
    invalid_quiz["type"] = json!("quiz");
    invalid_quiz["correct_option_id"] = json!("not a number");
    assert!(serde_json::from_value::<Poll>(invalid_quiz).is_err());
}

#[test]
fn incoming_ron_requires_explicit_legacy_tag_migration() {
    let source = poll();
    let decoded: Poll = serde_json::from_value(source).unwrap();
    let ron = ron::to_string(&decoded).unwrap();
    assert_eq!(ron::from_str::<Poll>(&ron).unwrap(), decoded);
    let known = ReportedPollType::Quiz;
    assert_eq!(ron::to_string(&known).unwrap(), r#""quiz""#);
    assert_eq!(ron::to_string(&PollType::Quiz).unwrap(), "quiz");
    assert!(ron::from_str::<ReportedPollType>("quiz").is_err());
    assert_eq!(ron::from_str::<ReportedPollType>(r#""quiz""#).unwrap(), known);
}

#[test]
fn outgoing_send_poll_keeps_its_closed_wire_type() {
    let request =
        SendPoll::new(ChatId(5), "Question?", [InputPollOption::new("yes")]).type_(PollType::Quiz);
    assert_eq!(serde_json::to_value(request).unwrap()["type"], "quiz");
    assert!(serde_json::from_str::<PollType>(r#""future/Quiz-β""#).is_err());
}
