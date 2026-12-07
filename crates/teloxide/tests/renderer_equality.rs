use teloxide::{
    types::{CustomEmojiId, MessageEntity, MessageEntityKind, User, UserId},
    utils::render::Renderer,
};

#[test]
fn equality_includes_entity_kind_and_payload() {
    let text = "😀";
    let len = 2;
    let mention = |id| {
        MessageEntity::text_mention(
            User {
                id: UserId(id),
                is_bot: false,
                first_name: "same".into(),
                last_name: None,
                username: None,
                language_code: None,
                is_premium: false,
                added_to_attachment_menu: false,
            },
            0,
            len,
        )
    };
    let date_time = |unix_time, format: &str| {
        MessageEntity::new(
            MessageEntityKind::DateTime {
                unix_time: Some(unix_time),
                date_time_format: Some(format.to_owned()),
            },
            0,
            len,
        )
    };
    let pairs = [
        (MessageEntity::bold(0, len), MessageEntity::italic(0, len)),
        (
            MessageEntity::text_link("https://example.com/one".parse().unwrap(), 0, len),
            MessageEntity::text_link("https://example.com/two".parse().unwrap(), 0, len),
        ),
        (
            MessageEntity::pre(Some("rust".into()), 0, len),
            MessageEntity::pre(Some("python".into()), 0, len),
        ),
        (
            MessageEntity::custom_emoji(CustomEmojiId("100".into()), 0, len),
            MessageEntity::custom_emoji(CustomEmojiId("200".into()), 0, len),
        ),
        (mention(100), mention(200)),
        (date_time(1, "t"), date_time(2, "t")),
        (date_time(1, "t"), date_time(1, "r")),
    ];
    for (a, b) in pairs {
        let a = [a];
        let b = [b];
        let lhs = Renderer::new(text, &a);
        let rhs = Renderer::new(text, &b);
        assert_ne!(lhs.as_html(), rhs.as_html());
        assert!(lhs != rhs, "different formatting compared equal: {:?} vs {:?}", a[0], b[0]);
        assert!(lhs == lhs.clone());
        assert!(lhs == Renderer::new(text, &a.clone()));
    }
}
