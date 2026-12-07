//! Offline candidate adapter. The Python runner owns the corpus and comparison.
use std::{
    hint::black_box,
    io::{self, BufRead, Write},
    time::Instant,
};
use teloxide::utils::render::Renderer;
use teloxide_core::types::{
    BotCommand, ChatId, CustomEmojiId, MessageEntity, MessageEntityKind, UserId, Utf16OffsetMap,
};

fn decode(s: &str) -> String {
    assert!(s.is_ascii() && s.len() % 2 == 0);
    String::from_utf8(
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect(),
    )
    .unwrap()
}

fn hex(s: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        write!(out, "{b:02x}").unwrap();
    }
    out
}

fn execute(fields: &[&str]) -> String {
    match fields {
        ["utf16", text, start, end] => {
            let text = decode(text);
            let map = Utf16OffsetMap::new(&text);
            let start: usize = start.parse().unwrap();
            let end: usize = end.parse().unwrap();
            match (map.byte_offset(start), map.byte_offset(end)) {
                (Some(a), Some(b)) if a <= b => format!("{a} {b}"),
                _ => "invalid".into(),
            }
        }
        ["id", id] => {
            let id = ChatId(id.parse().unwrap());
            if id.is_user() {
                "user".into()
            } else if id.is_group() {
                "group".into()
            } else if id.is_channel_or_supergroup() {
                "channel".into()
            } else {
                "none".into()
            }
        }
        ["user_url", id] => hex(UserId(id.parse().unwrap()).url().as_str()),
        ["render_date", text, unix, format, mode] => {
            let text = decode(text);
            let entities = [MessageEntity::new(
                MessageEntityKind::DateTime {
                    unix_time: Some(unix.parse().unwrap()),
                    date_time_format: Some((*format).to_owned()),
                },
                0,
                text.encode_utf16().count(),
            )];
            let renderer = Renderer::new(&text, &entities);
            hex(&if *mode == "html" { renderer.as_html() } else { renderer.as_markdown() })
        }
        ["render_emoji", text, id, mode] => {
            let text = decode(text);
            let entities = [MessageEntity::custom_emoji(
                CustomEmojiId((*id).into()),
                0,
                text.encode_utf16().count(),
            )];
            let renderer = Renderer::new(&text, &entities);
            hex(&if *mode == "html" { renderer.as_html() } else { renderer.as_markdown() })
        }
        ["bot_command", command, description, ephemeral] => {
            let mut command = BotCommand::new(decode(command), decode(description));
            command.is_ephemeral = match *ephemeral {
                "absent" => None,
                "0" => Some(false),
                "1" => Some(true),
                _ => panic!("invalid corpus"),
            };
            hex(&serde_json::to_string(&command).unwrap())
        }
        ["bench_utf16", text, repetitions, endpoints] => {
            let text = decode(text);
            let repetitions: usize = repetitions.parse().unwrap();
            let endpoints: Vec<usize> = endpoints.split(',').map(|s| s.parse().unwrap()).collect();
            // Includes map construction once per workload; no IPC/hex/parse in timed loop.
            let started = Instant::now();
            let mut checksum = 0usize;
            for _ in 0..repetitions {
                let map = Utf16OffsetMap::new(black_box(&text));
                for &offset in black_box(&endpoints) {
                    checksum = checksum.wrapping_add(map.byte_offset(offset).unwrap());
                }
            }
            format!("{} {checksum}", started.elapsed().as_nanos())
        }
        _ => panic!("unknown corpus operation"),
    }
}

fn main() -> io::Result<()> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        let line = line?;
        writeln!(out, "{}", execute(&line.split('\t').collect::<Vec<_>>()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn scalar_boundaries_survive_transport(chars in prop::collection::vec(any::<char>(), 0..128)) {
            let text: String = chars.into_iter().collect();
            let encoded = hex(&text);
            prop_assert_eq!(decode(&encoded), text.as_str());
            let mut utf16 = 0;
            for (byte, ch) in text.char_indices() {
                let offset = utf16.to_string();
                let reply = execute(&["utf16", &encoded, &offset, &offset]);
                prop_assert_eq!(reply, format!("{byte} {byte}"));
                if ch.len_utf16() == 2 {
                    let inside = (utf16 + 1).to_string();
                    prop_assert_eq!(execute(&["utf16", &encoded, &inside, &inside]), "invalid");
                }
                utf16 += ch.len_utf16();
            }
            let end = utf16.to_string();
            prop_assert_eq!(execute(&["utf16", &encoded, &end, &end]),
                            format!("{0} {0}", text.len()));
        }
    }
}
