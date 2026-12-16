use serde_json::Value;

fn frozen() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/bot-api-10.5/api.html.gz");
    let output = std::process::Command::new("gzip").arg("-dc").arg(path).output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

fn ty<'a>(ir: &'a Value, owner: &str, name: &str) -> &'a Value {
    for (owners, fields) in [("objects", "fields"), ("methods", "args")] {
        if let Some(obj) = ir[owners].as_array().unwrap().iter().find(|obj| obj["name"] == owner) {
            return &obj[fields]
                .as_array()
                .unwrap()
                .iter()
                .find(|field| field["name"] == name)
                .unwrap()["type"];
        }
    }
    panic!("no field {owner}.{name}");
}

#[test]
fn inline_query_length_follows_the_documented_bound() {
    let html = frozen();
    let ir = tba_dom_ir::ir_from_html_unchecked(&html).unwrap();
    assert_eq!(ty(&ir, "InlineQuery", "query")["max_len"], 256);
    let html = html.replace(
        "Text of the query (up to 256 characters)",
        "Text of the query (up to 255 characters)",
    );
    let ir = tba_dom_ir::ir_from_html_unchecked(&html).unwrap();
    assert_eq!(ty(&ir, "InlineQuery", "query")["max_len"], 255);
}

#[test]
fn codec_examples_and_username_suffixes_are_not_closed_domains() {
    let html = frozen();
    let mutated = html
        .replace("for example, “h264”, “h265”, or “av01”", "for example, “vp9”, “h265”, or “av01”")
        .replace(
            "Suggested username for the bot. The username must end with “bot”",
            "Suggested username for the bot. The username must end with “robot”",
        );
    assert_ne!(html, mutated);
    for input in [&html, &mutated] {
        let ir = tba_dom_ir::ir_from_html_unchecked(input).unwrap();
        for (owner, field) in
            [("VideoQuality", "codec"), ("KeyboardButtonRequestManagedBot", "suggested_username")]
        {
            assert_eq!(ty(&ir, owner, field)["one_of"], serde_json::json!([]));
        }
    }
}
