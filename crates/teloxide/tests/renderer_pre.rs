use teloxide::{
    types::{MessageEntity, MessageEntityKind},
    utils::render::Renderer,
};

#[test]
fn fenced_pre_keeps_only_source_newlines() {
    for language in [None, Some("rust")] {
        for (prefix, body, suffix) in [
            ("🦀before\n", "ai", ""),
            ("🦀before\n", "ai", "\nend"),
            ("🦀before ", "a\n🪐\n", " tail"),
            ("", "\na", ""),
        ] {
            let text = format!("{prefix}{body}{suffix}");
            let entities = [MessageEntity::new(
                MessageEntityKind::Pre { language: language.map(str::to_owned) },
                prefix.encode_utf16().count(),
                body.encode_utf16().count(),
            )];
            let formatter = Renderer::new(&text, &entities);
            assert_eq!(
                formatter.as_markdown(),
                format!("{prefix}```{}\n{body}```{suffix}", language.unwrap_or_default())
            );
        }
    }
}
