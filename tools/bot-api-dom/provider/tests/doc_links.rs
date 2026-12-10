use tba_parser::{get, ObjectData};

#[test]
fn description_links_keep_their_targets() {
    let html = r##"<h3>Recent changes</h3>
<h4>November 22, 2026</h4>
<p><strong>Bot API 10.5</strong></p>
<h3>Getting updates</h3>
<h4><a href="#getme">getMe</a></h4>
<p>Returns information about the bot in form of a <a href="#botfullinfo">BotFullInfo</a> object.</p>
<h4><a href="#botfullinfo">BotFullInfo</a></h4><p>Basic bot information.</p>
<table><thead><tr><th>Field</th><th>Type</th><th>Description</th></tr></thead>
<tbody>
<tr><td>id</td><td>Integer</td><td>Optional. Unique <a href="#botfullinfo">identifier</a> here, see <a href="https://telegram.org/faq">FAQ</a>. Requires the <em>can_manage_stories</em> right and <strong>must</strong> use <code>code</code></td></tr>
</tbody></table>"##;
    let parsed = get(html).expect("mini doc parses");
    let method = &parsed.methods[0];
    assert_eq!(
        method.description_links,
        vec![("BotFullInfo".to_string(), "#botfullinfo".to_string())]
    );
    let ObjectData::Fields(fields) = &parsed.objects[0].data else {
        panic!("BotFullInfo must have fields");
    };
    assert_eq!(
        fields[0].links,
        vec![
            ("identifier".to_string(), "#botfullinfo".to_string()),
            (
                "FAQ".to_string(),
                "https://telegram.org/faq".to_string()
            ),
        ]
    );
    assert_eq!(
        fields[0].description,
        "Optional. Unique identifier here, see FAQ. Requires the can_manage_stories right and must use code"
    );
    assert_eq!(
        fields[0].description_md,
        "Optional. Unique [identifier] here, see [FAQ]. Requires the _can_manage_stories_ right and **must** use `code`"
    );
}
