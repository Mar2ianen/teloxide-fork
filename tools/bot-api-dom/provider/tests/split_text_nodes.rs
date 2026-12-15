use tba_parser::{get, Type};

/// Minimized from the pilot `split-text-nodes` variant: an HTML comment
/// splitting a text node inside the word `false` of a prose default
/// (separate `Defaults to …` sentence, the shape the provider extracts).
/// DOM text content is unchanged, so the parse must be unchanged.
#[test]
fn comment_split_inside_default_word_preserves_meaning() {
    let html = r##"<h3>Recent changes</h3>
<h4>November 22, 2026</h4>
<p><strong>Bot API 10.5</strong></p>
<h3>Getting updates</h3>
<h4><a href="#getme">getMe</a></h4>
<p>Returns information about the bot in form of a <a href="#botfullinfo">BotFullInfo</a> object.</p>
<h4><a href="#botfullinfo">BotFullInfo</a></h4><p>Basic bot information.</p>
<table><thead><tr><th>Field</th><th>Type</th><th>Description</th></tr></thead>
<tbody>
<tr><td>flag</td><td>Boolean</td><td>Optional. A flag. Defaults to fal<!--split-->se.</td></tr>
<tr><td>word</td><td>String</td><td>Optional. Some<!--split--> text</td></tr>
</tbody></table>"##;
    let parsed = get(html).expect("comment-split text must parse like unsplit text");
    let bot = &parsed.objects[0];
    let tba_parser::ObjectData::Fields(fields) = &bot.data else {
        panic!("BotFullInfo must have fields");
    };
    let flag = fields.iter().find(|f| f.name == "flag").unwrap();
    assert_eq!(
        flag.kind,
        Type::Bool { const_value: None, default: Some(false) }
    );
    let word = fields.iter().find(|f| f.name == "word").unwrap();
    assert!(
        word.description.contains("Some text"),
        "split description lost text: {:?}",
        word.description
    );
}
