use serde_json::Value;

fn frozen() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/bot-api-10.5/api.html.gz");
    let output = std::process::Command::new("gzip").arg("-dc").arg(path).output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

fn args<'a>(ir: &'a Value, method: &str) -> (bool, &'a Vec<Value>) {
    let method = ir["methods"].as_array().unwrap().iter().find(|m| m["name"] == method).unwrap();
    (method["multipart"].as_bool().unwrap(), method["args"].as_array().unwrap())
}

fn cover(ir: &Value) -> &Value {
    args(ir, "sendVideo").1.iter().find(|p| p["name"] == "cover").unwrap()
}

fn mutate_cover_row(html: &str, change: impl FnOnce(&str) -> String) -> String {
    let start_method = html.find("name=\"sendvideo\"").unwrap();
    let start = start_method + html[start_method..].find("<td>cover</td>").unwrap();
    let end = start + html[start..].find("</tr>").unwrap();
    let row = &html[start..end];
    let mutated = change(row);
    assert_ne!(row, mutated);
    format!("{}{}{}", &html[..start], mutated, &html[end..])
}

#[test]
fn cover_supports_upload_and_string_references_without_becoming_required() {
    let html = frozen();
    let ir = tba_dom_ir::ir_from_html_unchecked(&html).unwrap();
    let original = cover(&ir);
    assert_eq!(original["required"], false);
    let docs = original["description"].as_str().unwrap();
    for documented_shape in ["Pass a file_id", "HTTP URL", "attach://<file_attach_name>"] {
        assert!(docs.contains(documented_shape), "{docs}");
    }
    assert!(args(&ir, "sendVideo").0);
    let kind = &original["type"];
    assert_eq!(kind["kind"], "or");
    assert_eq!(kind["items"].as_array().unwrap().len(), 2);
    assert_eq!(kind["items"][0]["name"], "InputFile");
    assert_eq!(kind["items"][1]["kind"], "string");
    assert_eq!(kind["rules"], serde_json::json!(["MultipartReference"]));

    let without_reference = mutate_cover_row(&html, |row| row.replace("attach://", "local://"));
    let changed = tba_dom_ir::ir_from_html_unchecked(&without_reference).unwrap();
    assert_eq!(cover(&changed)["type"]["rules"], serde_json::json!([]));
    assert_eq!(cover(&changed)["type"]["items"], kind["items"]);
    assert_eq!(cover(&changed)["required"], false);
    assert!(args(&changed, "sendVideo").0);

    let wrong_union = mutate_cover_row(&html, |row| {
        row.replace("<a href=\"#inputfile\">InputFile</a> or String", "Integer or String")
    });
    let changed = tba_dom_ir::ir_from_html_unchecked(&wrong_union).unwrap();
    assert_eq!(cover(&changed)["type"]["rules"], serde_json::json!([]));
}
