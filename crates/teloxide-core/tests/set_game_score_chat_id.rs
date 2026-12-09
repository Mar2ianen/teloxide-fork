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
fn set_game_score_score_is_serialized_as_given() {
    // Permissive client representation: the score is sent exactly as
    // given, including values above the u32/int32 range the server may
    // reject (no client-side clamping).
    for score in [0_u64, 10, u64::from(u32::MAX), u64::from(u32::MAX) + 1] {
        let payload = SetGameScore::new(UserId(7), score, ChatId(42), MessageId(1));
        let json = serde_json::to_value(payload).unwrap();
        assert_eq!(json["score"], score, "{score}");
    }
}
