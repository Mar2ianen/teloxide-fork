use super::{
    fixture_html, fixture_markdown,
    fixture_message::Message,
    fixture_render::{RenderMessageTextHelper, Renderer},
};

/// Fixed ordinary message shapes; used by both native tests and the actual
/// Workerd Bot fixture. Offsets are UTF-16: "one" (3), emoji (2), LF (1).
pub fn quote_line_feed_routes() -> Result<(), String> {
    const BODY: &str = "one🪐\nplain";

    for (kind, markdown, html) in [
        ("blockquote", "**>one*🪐*\nplain", "<blockquote>one<b>🪐</b>\n</blockquote>plain"),
        (
            "expandable_blockquote",
            "**>one*🪐*||\nplain",
            "<blockquote expandable>one<b>🪐</b>\n</blockquote>plain",
        ),
    ] {
        // The standalone helpers have their own formatting implementation.
        let (fragment_md, fragment_html) = if kind == "blockquote" {
            (fixture_markdown::blockquote("one*🪐*\n"), fixture_html::blockquote("one<b>🪐</b>\n"))
        } else {
            (
                fixture_markdown::expandable_blockquote("one*🪐*\n"),
                fixture_html::expandable_blockquote("one<b>🪐</b>\n"),
            )
        };
        if format!("{fragment_md}plain") != markdown || format!("{fragment_html}plain") != html {
            return Err(format!("{kind}: standalone helper diverged from Renderer"));
        }

        let entities = serde_json::json!([
            {"type": kind, "offset": 0, "length": 6},
            {"type": "bold", "offset": 3, "length": 2}
        ]);
        for caption in [false, true] {
            let mut wire = serde_json::json!({
                "message_id": 1, "date": 1760000000,
                "chat": {"id": 42, "type": "private", "first_name": "Fixture"}
            });
            if caption {
                wire["photo"] = serde_json::json!([
                    {"file_id": "f", "file_unique_id": "u", "width": 1, "height": 1}
                ]);
                wire["caption"] = serde_json::json!(BODY);
                wire["caption_entities"] = entities.clone();
            } else {
                wire["text"] = serde_json::json!(BODY);
                wire["entities"] = entities.clone();
            }
            let top: Message =
                serde_json::from_value(wire.clone()).map_err(|error| error.to_string())?;
            let parent: Message = serde_json::from_value(serde_json::json!({
                "message_id": 2, "date": 1760000000, "text": "reply",
                "chat": {"id": 42, "type": "private", "first_name": "Fixture"},
                "reply_to_message": wire
            }))
            .map_err(|error| error.to_string())?;
            let reply = parent.reply_to_message().ok_or("fixture reply missing")?;
            for (route, msg) in [("top", &top), ("reply", reply)] {
                let (md, ht, source, absent) = if caption {
                    (
                        msg.markdown_caption(),
                        msg.html_caption(),
                        msg.caption_entities(),
                        [msg.markdown_text(), msg.html_text()],
                    )
                } else {
                    (
                        msg.markdown_text(),
                        msg.html_text(),
                        msg.entities(),
                        [msg.markdown_caption(), msg.html_caption()],
                    )
                };
                if md.as_deref() != Some(markdown)
                    || ht.as_deref() != Some(html)
                    || absent.iter().any(Option::is_some)
                {
                    return Err(format!(
                        "{kind}, route={route}, caption={caption}: got Markdown {md:?}, HTML \
                         {ht:?}"
                    ));
                }
                let source = source.ok_or("fixture entities missing")?;
                let checked = Renderer::try_new(BODY, source).map_err(|error| error.to_string())?;
                let direct = Renderer::new(BODY, source);
                if (checked.as_markdown(), checked.as_html())
                    != (direct.as_markdown(), direct.as_html())
                {
                    return Err(format!(
                        "{kind}, route={route}, caption={caption}: checked renderer drifted"
                    ));
                }
            }
        }
    }
    Ok(())
}
