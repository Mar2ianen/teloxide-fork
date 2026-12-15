//! Dev/differential tool: reads JSONL inputs on stdin
//! (`{"id": "...", "input": "..."}` per line) and writes one JSON object
//! per input with the `find` entities in corpus-417 shape.
//!
//! Used by the local intense differential runs against the pinned TDLib
//! `render-oracle` binary; the ordinary CI differential
//! (`tests/differential_417.rs`) needs neither tool.

use std::io::Read;

use teloxide_url::{find, Kind};

fn kind_name(kind: Kind) -> String {
    match kind {
        Kind::Url => "url".into(),
        Kind::Email => "email".into(),
        Kind::Mention => "mention".into(),
        Kind::UserId(id) => format!("user_id:{id}"),
        Kind::Hashtag => "hashtag".into(),
        Kind::Cashtag => "cashtag".into(),
        Kind::BotCommand => "bot_command".into(),
    }
}

fn main() {
    let mut stdin = String::new();
    std::io::stdin().read_to_string(&mut stdin).unwrap();
    for line in stdin.lines().filter(|l| !l.trim().is_empty()) {
        let row: serde_json::Value = serde_json::from_str(line).unwrap();
        let id = row["id"].as_str().unwrap_or("").to_string();
        let input = row["input"].as_str().unwrap_or("").to_string();
        let entities: Vec<serde_json::Value> = find(&input)
            .iter()
            .map(|f| {
                let span = f.span.clone().unwrap_or(0..0);
                serde_json::json!({
                    "kind": kind_name(f.kind),
                    "offset_utf16": input[..span.start].encode_utf16().count(),
                    "length_utf16": input[span].encode_utf16().count(),
                })
            })
            .collect();
        println!("{}", serde_json::json!({"id": id, "input": input, "entities": entities}));
    }
}
