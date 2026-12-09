use teloxide::{
    types::{MessageEntity, MessageEntityKind},
    utils::render::Renderer,
};

#[test]
fn public_renderer_reports_unrepresented_entity_semantics() {
    let text = "@name";
    let entities = [MessageEntity::new(MessageEntityKind::Mention, 0, 5)];
    let renderer = Renderer::new(text, &entities);

    assert!(renderer.has_passthrough_entities());
    assert_eq!(renderer.passthrough_entities().collect::<Vec<_>>(), [&MessageEntityKind::Mention]);
    assert_eq!(renderer.as_html(), text);
    assert_eq!(renderer.as_markdown(), text);
}

#[test]
fn no_renderable_tags_still_escape_literal_text() {
    let text = "@name <🦀> & a.b #tag _literal_";
    let mention = MessageEntity::new(MessageEntityKind::Mention, 0, 5);
    for entities in [&[][..], &[mention][..]] {
        let renderer = Renderer::new(text, entities);
        assert_eq!(renderer.has_passthrough_entities(), !entities.is_empty());
        assert_eq!(renderer.as_markdown(), r"@name <🦀\> & a\.b \#tag \_literal\_");
        assert_eq!(renderer.as_html(), "@name &lt;🦀&gt; &amp; a.b #tag _literal_");
    }
}
