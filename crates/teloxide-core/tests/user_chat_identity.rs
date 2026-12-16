use teloxide_core::{
    payloads::{SendMessage, SendMessageSetters},
    types::{ChatId, Recipient, UserId, UserIdOutOfChatRange},
};

#[test]
fn unsigned_conversions_are_lossless_or_return_the_original_user() {
    let edge = i64::MAX as u64;
    let representable = [0, 1, (1 << 40) - 1, 1 << 40, (1 << 52) - 1, edge - 1, edge];
    let mut previous = None;
    for raw in representable {
        let user = UserId(raw);
        let chat = ChatId::try_from(user).unwrap();
        if raw == 0 {
            // #176 contract decision: ChatId(0) aligns with TDLib
            // DialogId(0) = None, so the zero conversion is lossless on
            // the wire but does not round-trip through `as_user`/`==`.
            assert_eq!(chat.as_user(), None);
            assert_ne!(chat, user);
        } else {
            assert_eq!(chat.as_user(), Some(user));
            assert_eq!(chat, user);
        }
        assert!(previous.is_none_or(|previous| previous < chat));
        previous = Some(chat);

        let payload = SendMessage::new("test").chat_id(Recipient::try_from(user).unwrap());
        assert_eq!(serde_json::to_value(payload).unwrap()["chat_id"].as_u64(), Some(raw));
    }

    for raw in [edge + 1, edge + 2, u64::MAX - 1, u64::MAX] {
        let user = UserId(raw);
        assert_eq!(ChatId::try_from(user), Err(UserIdOutOfChatRange(user)));
        assert_eq!(Recipient::try_from(user), Err(UserIdOutOfChatRange(user)));
        for chat in [ChatId(-1), ChatId(i64::MIN), ChatId(i64::MAX)] {
            assert_ne!(chat, user);
            assert_ne!(user, chat);
        }
    }
}

proptest::proptest! {
    #[test]
    fn conversion_is_injective(left: u64, right: u64) {
        use proptest::prop_assert_eq;
        let l = ChatId::try_from(UserId(left));
        let r = ChatId::try_from(UserId(right));
        prop_assert_eq!(l.is_ok(), left <= i64::MAX as u64);
        prop_assert_eq!(r.is_ok(), right <= i64::MAX as u64);
        if let (Ok(l), Ok(r)) = (l, r) {
            prop_assert_eq!(l.as_user(), Some(UserId(left)));
            prop_assert_eq!(r.as_user(), Some(UserId(right)));
            prop_assert_eq!(l == r, left == right);
        }
    }
}
