use std::io::Read;

#[test]
fn full_snapshot_retains_story_feedback_and_html_video_constraints() {
    // Decompress the checked-in source, not a copied snippet or regenerated
    // fixture.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/bot-api-10.5/api.html.gz");
    let output = std::process::Command::new("gzip").arg("-dc").arg(path).output().unwrap();
    assert!(output.status.success());
    let mut html = String::new();
    output.stdout.as_slice().read_to_string(&mut html).unwrap();
    let parsed = tba_parser::get(&html).unwrap();
    let ir = tba_dom_ir::build_ir(&parsed, &tba_dom_ir::sha256_hex(html.as_bytes())).unwrap();
    let methods = ir["methods"].as_array().unwrap();
    let check = |method: &str, arg: &str, expected: &[i64]| {
        let method = methods.iter().find(|m| m["name"] == method).unwrap();
        let arg = method["args"].as_array().unwrap().iter().find(|a| a["name"] == arg).unwrap();
        assert_eq!(arg["type"]["one_of"], serde_json::json!(expected));
    };
    check("setMySettings", "inline_feedback_share_denominator", &[0, 1, 10, 100, 1000]);
    for method in ["postStory", "repostStory"] {
        check(method, "active_period", &[21600, 43200, 86400, 172800]);
    }
    let video = ir["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["name"] == "InlineQueryResultVideo")
        .unwrap();
    let content = video["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "input_message_content")
        .unwrap();
    assert_eq!(
        content["type"]["rules"],
        serde_json::json!(["RequiredWhen(HtmlInlineVideoResult)"])
    );
}
