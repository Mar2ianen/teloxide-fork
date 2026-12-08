use teloxide::{
    types::{CustomEmojiId, MessageEntity, MessageEntityKind},
    utils::render::Renderer,
};

#[test]
fn markdown_custom_emoji_is_not_an_ordinary_link() {
    let entities = [
        MessageEntity::new(
            MessageEntityKind::CustomEmoji {
                custom_emoji_id: CustomEmojiId("5368324170671202286".into()),
            },
            2,
            2,
        ),
        MessageEntity::new(
            MessageEntityKind::TextLink { url: "https://example.com".parse().unwrap() },
            5,
            4,
        ),
    ];
    let renderer = Renderer::new("x 👍 link", &entities);

    assert_eq!(
        renderer.as_html(),
        "x <tg-emoji emoji-id=\"5368324170671202286\">👍</tg-emoji> <a href=\"https://example.com/\">link</a>"
    );
    assert_eq!(
        renderer.as_markdown(),
        "x ![👍](tg://emoji?id=5368324170671202286) [link](https://example.com/)"
    );
}
