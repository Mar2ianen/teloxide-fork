use teloxide::{
    types::{CustomEmojiId, MessageEntity},
    utils::render::Renderer,
};

#[test]
fn equality_includes_entity_kind_and_payload() {
    let text = "😀";
    let len = 2;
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
