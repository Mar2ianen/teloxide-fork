use teloxide_core::types::{Message, Seconds};

#[test]
fn reads_duration_through_a_borrowed_service_message() {
    for seconds in [0, 3600] {
        let wire = serde_json::json!({
            "message_id": 1,
            "date": 1700000000,
            "chat": {"id": -100123, "type": "supergroup", "title": "group"},
            "video_chat_ended": {"duration": seconds},
        });
        let message: Message = serde_json::from_value(wire.clone()).unwrap();
        let event = message.video_chat_ended().unwrap();
        assert_eq!(event.duration(), Seconds::from_seconds(seconds));
        assert_eq!(
            serde_json::to_value(&message).unwrap()["video_chat_ended"],
            wire["video_chat_ended"]
        );
    }
}
