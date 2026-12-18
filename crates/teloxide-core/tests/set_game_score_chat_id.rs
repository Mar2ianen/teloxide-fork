use teloxide_core::{
    payloads::SetGameScore,
    types::{ChatId, MessageId, UserId},
};

#[test]
fn set_game_score_chat_id_is_signed_wide() {
    for chat_id in [42_i64, -1_001_234_567_890_123, 5_000_000_000] {
        let payload = SetGameScore::new(UserId(7), 10, ChatId(chat_id), MessageId(1));
        let json = serde_json::to_value(payload).unwrap();
        assert_eq!(json["chat_id"], chat_id, "{chat_id}");
        assert_eq!(json["user_id"], 7);
        assert_eq!(json["message_id"], 1);
    }
}

#[test]
fn game_score_validation_contains_the_signed_boundary() {
    use teloxide_core::{
        payloads::SetGameScoreInline,
        requests::{InvalidValueReason, RequestFieldPath, RequestValidationError, Validate},
    };

    for score in [i32::MIN, -1, 0, 1, i32::MAX] {
        let normal = SetGameScore::new(UserId(7), score, ChatId(42), MessageId(1));
        let inline = SetGameScoreInline::new(UserId(7), score, "inline".to_owned());
        let expected = if score < 0 {
            Err(RequestValidationError::InvalidValue {
                path: RequestFieldPath::field("score"),
                reason: InvalidValueReason::MustBeInRange { min: 0, max: i32::MAX as usize },
            })
        } else {
            Ok(())
        };
        assert_eq!(Validate::validate(&normal), expected);
        assert_eq!(Validate::validate(&inline), expected);
        if expected.is_ok() {
            assert_eq!(serde_json::to_value(normal).unwrap()["score"], score);
            assert_eq!(serde_json::to_value(inline).unwrap()["score"], score);
        }
    }
}
