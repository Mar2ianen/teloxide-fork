use teloxide::{
    types::{CustomEmojiId, MessageEntity, MessageEntityKind as Kind, User, UserId},
    utils::render::Renderer,
};

fn mention(id: u64, name: &str) -> Kind {
    Kind::TextMention {
        user: User {
            id: UserId(id),
            is_bot: false,
            first_name: name.into(),
            last_name: None,
            username: None,
            language_code: None,
            is_premium: false,
            added_to_attachment_menu: false,
        },
    }
}

fn date_time(unix_time: Option<i64>, format: Option<&str>) -> Kind {
    Kind::DateTime { unix_time, date_time_format: format.map(str::to_owned) }
}

fn rendered_kinds() -> Vec<Kind> {
    vec![
        Kind::Bold,
        Kind::Blockquote,
        Kind::ExpandableBlockquote,
        Kind::Italic,
        Kind::Underline,
        Kind::Strikethrough,
        Kind::Spoiler,
        Kind::Code,
        Kind::Pre { language: None },
        Kind::Pre { language: Some("rust".into()) },
        Kind::Pre { language: Some("python".into()) },
        Kind::TextLink { url: "https://example.com/one".parse().unwrap() },
        Kind::TextLink { url: "https://example.com/two".parse().unwrap() },
        mention(100, "same"),
        mention(200, "same"),
        Kind::CustomEmoji { custom_emoji_id: CustomEmojiId("100".into()) },
        Kind::CustomEmoji { custom_emoji_id: CustomEmojiId("200".into()) },
        date_time(Some(1), None),
        date_time(Some(1), Some("t")),
        date_time(Some(2), Some("t")),
        date_time(Some(1), Some("r")),
    ]
}

#[test]
fn equality_laws_and_every_rendered_kind_and_payload() {
    // All kinds share the same span and tag positions. The astral scalar also
    // exercises the distinction between UTF-16 offsets and UTF-8 bytes.
    let text = "😀\na";
    let len = text.encode_utf16().count();
    let entities: Vec<_> =
        rendered_kinds().into_iter().map(|kind| [MessageEntity::new(kind, 0, len)]).collect();
    let second = entities.clone();
    let third = entities.clone();

    let a: Vec<_> = entities.iter().map(|entities| Renderer::new(text, entities)).collect();
    let b: Vec<_> = second.iter().map(|entities| Renderer::new(text, entities)).collect();
    let c: Vec<_> = third.iter().map(|entities| Renderer::new(text, entities)).collect();

    for (i, lhs) in a.iter().enumerate() {
        let check_reflexive = |r: &Renderer<'_>, same: &Renderer<'_>| assert!(r == same);
        check_reflexive(lhs, lhs);
        for (j, rhs) in b.iter().enumerate() {
            let equal = i == j;
            assert_eq!(lhs == rhs, equal, "renderer entries {i} and {j}");
            assert_eq!(rhs == lhs, equal, "symmetry of entries {i} and {j}");
            for end in &c {
                if lhs == rhs && rhs == end {
                    assert!(lhs == end, "transitivity of entries {i} and {j}");
                }
            }
        }
    }
}

#[test]
fn equality_uses_renderer_state_not_the_raw_entity_objects() {
    let a = [MessageEntity::new(mention(100, "before"), 0, 1)];
    let b = [MessageEntity::new(mention(100, "after"), 0, 1)];
    assert!(Renderer::new("x", &a) == Renderer::new("x", &b));

    let moved = [MessageEntity::new(mention(100, "before"), 1, 1)];
    assert!(Renderer::new("xx", &a) != Renderer::new("xx", &moved));
    assert!(Renderer::new("x", &a) != Renderer::new("y", &a));

    // The passthrough sequence is compared even when visible output is the same.
    let entity = |kind, offset| MessageEntity::new(kind, offset, 1);
    let passthrough = [entity(Kind::Mention, 0), entity(date_time(None, Some("t")), 1)];
    let copied = passthrough.clone();
    let moved = [entity(Kind::Mention, 1), entity(date_time(None, Some("t")), 0)];
    let different_kind = [entity(Kind::Hashtag, 0), entity(date_time(None, Some("t")), 1)];
    let different_payload = [entity(Kind::Mention, 0), entity(date_time(None, Some("r")), 1)];
    let reversed = [passthrough[1].clone(), passthrough[0].clone()];

    let actual = Renderer::new("xy", &passthrough);
    assert!(actual == Renderer::new("xy", &copied));
    assert!(actual == Renderer::new("xy", &moved));
    for other in [&different_kind[..], &different_payload, &reversed, &passthrough[..1], &[]] {
        let other = Renderer::new("xy", other);
        assert!(actual != other);
        assert!(other != actual);
        assert_eq!(actual.as_html(), other.as_html());
        assert_eq!(actual.as_markdown(), other.as_markdown());
    }
}
