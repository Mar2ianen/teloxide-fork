use serde_json::json;
use telorite::types::{Poll, PollType, ReportedPollType, Update, UpdateKind};

#[test]
fn cbor_poll_and_update_round_trip_unknown_and_preserve_known_wire_strings() {
    for (tag, expected) in [
        ("quiz", ReportedPollType::Quiz),
        ("future/Quiz-β", ReportedPollType::Unknown("future/Quiz-β".to_owned())),
    ] {
        let wire = json!({
            "id": "p",
            "question": "Question?",
            "options": [{"text": "yes", "voter_count": 0, "persistent_id": "yes-1"}],
            "is_closed": false,
            "total_voter_count": 0,
            "is_anonymous": true,
            "type": tag,
            "allows_multiple_answers": false
        });
        let poll: Poll = serde_cbor::from_slice(&serde_cbor::to_vec(&wire).unwrap()).unwrap();
        assert_eq!(poll.poll_type, expected);
        assert_eq!(
            serde_cbor::from_slice::<serde_json::Value>(&serde_cbor::to_vec(&poll).unwrap())
                .unwrap(),
            wire
        );
        let envelope = json!({"update_id": 41, "poll": wire});
        let update: Update =
            serde_cbor::from_slice(&serde_cbor::to_vec(&envelope).unwrap()).unwrap();
        assert_eq!(update.kind, UpdateKind::Poll(poll));
    }
    assert_eq!(
        serde_cbor::to_vec(&PollType::Quiz).unwrap(),
        serde_cbor::to_vec(&ReportedPollType::Quiz).unwrap()
    );
}
