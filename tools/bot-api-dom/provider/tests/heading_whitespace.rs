use tba_parser::get;

#[test]
fn heading_padding_preserves_names_and_classification() {
    let html = r##"<h3>Recent changes</h3>
<h4>November 22, 2026</h4>
<p><strong>Bot API 10.5</strong></p>
<h3>Getting updates</h3>
<h4><a href="#getme">getMe</a></h4>
<p>Returns information about the bot in form of a <a href="#botfullinfo">BotFullInfo</a> object.</p>
<h4><a href="#botfullinfo">BotFullInfo</a></h4><p>Basic bot information.</p>"##;
    for padding in [" ", "\n\t", "&#160;", "<em>&nbsp;</em>"] {
        let variant = html
            .replace(
                "November 22, 2026",
                &format!("{padding}November 22, 2026{padding}"),
            )
            .replace(
                "Getting updates",
                &format!("{padding}Getting updates{padding}"),
            )
            .replace("<h4><a", &format!("<h4>{padding}<a"))
            .replace("</a></h4>", &format!("</a>{padding}</h4>"));
        let parsed = get(&variant).unwrap();
        assert_eq!(parsed.methods.len(), 1);
        assert_eq!(parsed.methods[0].name, "getMe");
        assert_eq!(parsed.objects.len(), 1);
        assert_eq!(parsed.objects[0].name, "BotFullInfo");
    }
}
