//! Live differential test for #417: `teloxide_url::find` against the
//! pinned-TDLib corpus (51 inputs; TDLib revision
//! `f10611ee1f03f91ddae8185483a1ccfd3d664668`).
//!
//! Lightweight by design for CI: 51 bounded inputs, no oracle binary, no
//! fuzzing. Intensive local runs (oracle re-builds, generated probes,
//! cargo-fuzz campaigns) are separate and their minimized findings land
//! here as corpus rows.

use std::collections::BTreeMap;

use teloxide_url::{find, Kind};

const CORPUS: &str = include_str!("fixtures/corpus-417.jsonl");
const REPO_CORPUS_REL: &str = "../../fuzz/entity-proptest/tdlib-oracle/corpus-417.jsonl";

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

fn live_entities(input: &str) -> Vec<(String, usize, usize)> {
    find(input)
        .iter()
        .map(|f| {
            let span = f.span.clone().expect("visible-text findings carry a span");
            let offset = input[..span.start].encode_utf16().count();
            let length = input[span.clone()].encode_utf16().count();
            (kind_name(f.kind), offset, length)
        })
        .collect()
}

#[test]
fn corpus_417_all_agree() {
    // The crate-local fixture copy must stay byte-identical to the
    // repository corpus owned by the TDLib oracle lane.
    let repo_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(REPO_CORPUS_REL);
    if let Ok(repo_corpus) = std::fs::read_to_string(&repo_path) {
        assert_eq!(repo_corpus, CORPUS, "corpus copies diverged: {REPO_CORPUS_REL}");
    }

    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut total = 0usize;
    for line in CORPUS.lines().filter(|l| !l.trim().is_empty()) {
        total += 1;
        let row: serde_json::Value = serde_json::from_str(line).unwrap();
        let id = row["id"].as_str().unwrap();
        let input = row["input"].as_str().unwrap();
        let classification = row["classification"].as_str().unwrap();
        *counts.entry(classification.to_string()).or_default() += 1;

        let expected: Vec<(String, usize, usize)> = row["tdlib"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                (
                    e["kind"].as_str().unwrap().to_string(),
                    e["offset_utf16"].as_u64().unwrap() as usize,
                    e["length_utf16"].as_u64().unwrap() as usize,
                )
            })
            .collect();

        let mut live = live_entities(input);
        let mut want = expected;
        live.sort();
        want.sort();
        assert_eq!(live, want, "case {id}: input={input:?}");
        assert_eq!(
            row["teloxide_url"], row["tdlib"],
            "case {id}: stored teloxide_url column must equal tdlib after the #417 fixes"
        );
    }
    assert_eq!(total, 51, "corpus size changed; update the #417 counts deliberately");
    assert_eq!(counts.get("agree"), Some(&51), "classifications: {counts:?}");
}
