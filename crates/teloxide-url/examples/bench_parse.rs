//! Manual micro-benchmark (no criterion dependency in the leaf):
//! times `find`, `parse_telegram_link` and the builders over the
//! corpus-417 inputs plus a maximum-size text. Run with
//! `cargo run --release -p teloxide-url --example bench_parse`.
//! Numbers are host-specific; use them only as a regression smoke signal.

use std::time::Instant;

use teloxide_url::{find, parse_telegram_link, private_message_url, profile_url};

const CORPUS: &str = include_str!("../tests/fixtures/corpus-417.jsonl");

fn main() {
    let inputs: Vec<String> = CORPUS
        .lines()
        .filter_map(|l| {
            let v: serde_json::Value = serde_json::from_str(l).ok()?;
            v["input"].as_str().map(str::to_string)
        })
        .collect();
    let big =
        "x ".repeat(1024) + " https://example.org/path @alice #news $USD /start@some_bot a@b.com";
    let all: Vec<String> = inputs.iter().cloned().chain(std::iter::once(big)).collect();
    const N: usize = 2000;

    let t = Instant::now();
    let mut acc = 0usize;
    for _ in 0..N {
        for s in &all {
            acc += find(s).len();
        }
    }
    let find_ms = t.elapsed().as_millis();
    println!("find: {:?} total over {}x{} inputs (acc={acc})", t.elapsed(), N, all.len());
    println!("FIND_MS={find_ms}");

    let t = Instant::now();
    let mut acc = 0usize;
    for _ in 0..N {
        for s in &all {
            acc += usize::from(parse_telegram_link(s).is_some());
        }
    }
    let parse_ms = t.elapsed().as_millis();
    println!("parse_telegram_link: {:?} (acc={acc})", t.elapsed());
    println!("PARSE_MS={parse_ms}");

    let t = Instant::now();
    let mut acc = 0usize;
    for i in 1..=100_000i64 {
        acc += usize::from(profile_url("alice").is_some());
        acc += usize::from(private_message_url(i, 42, None, Some(7), None).is_some());
    }
    let builders_ms = t.elapsed().as_millis();
    println!("builders: {:?} for 200k builds (acc={acc})", t.elapsed());
    println!("BUILDERS_MS={builders_ms}");
}
