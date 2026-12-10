#![no_main]

use libfuzzer_sys::fuzz_target;
use teloxide::{
    types::{MessageEntity, MessageEntityKind},
    utils::render::Renderer,
};

const ATOMS: &[&str] = &[
    "a", "ж", "中", "🦀", "🪐", "e\u{301}", "👩\u{200d}💻", "&", "<", ">", "\"", "\\",
    "_", "*", "[", "]", "(", ")", "~", "\u{60}", "#", "+", "-", "=", "|", "{", "}", ".", "!",
    // This final entry is excluded at a required line's end.
    " ",
];

fn take(input: &mut impl Iterator<Item = u8>) -> usize {
    usize::from(input.next().unwrap_or_default())
}

fn line(input: &mut impl Iterator<Item = u8>, nonempty: bool) -> String {
    let len = take(input) % 12 + usize::from(nonempty);
    (0..len)
        .map(|i| {
            let alphabet = ATOMS.len() - usize::from(nonempty && i + 1 == len);
            ATOMS[take(input) % alphabet]
        })
        .collect()
}

fn append_html_literal(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
}

fn append_md_literal(out: &mut String, text: &str) {
    // Telegram formatting options, not teloxide::utils::markdown::escape.
    for ch in text.chars() {
        if "\\_*[]()~\u{60}>#+-=|{}.!".contains(ch) {
            out.push('\\');
        }
        out.push(ch);
    }
}

fuzz_target!(|bytes: &[u8]| {
    let mut input = bytes.iter().copied();
    let shape = take(&mut input);
    let prefix = (shape & 1 != 0).then(|| line(&mut input, true) + "\n").unwrap_or_default();
    let suffix = (shape & 2 != 0).then(|| "\n".to_owned() + &line(&mut input, true)).unwrap_or_default();

    // Construct only valid, line-aligned spans. In particular a separator LF is
    // outside the span; an empty *interior* line is a valid part of a quote.
    let count = 1 + take(&mut input) % 6;
    let lines: Vec<_> = (0..count)
        .map(|i| line(&mut input, i == 0 || i + 1 == count))
        .collect();
    let body = lines.join("\n");
    let text = format!("{prefix}{body}{suffix}");
    let offset = prefix.encode_utf16().count();
    let length = body.encode_utf16().count();

    for expandable in [false, true] {
        let kind = if expandable {
            MessageEntityKind::ExpandableBlockquote
        } else {
            MessageEntityKind::Blockquote
        };
        let entity = [MessageEntity::new(kind, offset, length)];
        let renderer = Renderer::new(&text, &entity);
        assert!(!renderer.has_passthrough_entities());

        // Declarative byte-level oracle over prepared lines, independent of
        // Renderer's tag sorting and UTF-16 traversal. Assert the entire wire
        // string, so leaked prefixes, dropped text and wrong kinds all fail.
        let mut html = String::new();
        append_html_literal(&mut html, &prefix);
        html.push_str(if expandable { "<blockquote expandable>" } else { "<blockquote>" });
        append_html_literal(&mut html, &body);
        html.push_str("</blockquote>");
        append_html_literal(&mut html, &suffix);
        assert_eq!(renderer.as_html(), html, "HTML; offset={offset} length={length} expandable={expandable}");

        let mut md = String::new();
        append_md_literal(&mut md, &prefix);
        md.push_str("**");
        for (index, line) in lines.iter().enumerate() {
            if index != 0 {
                md.push('\n');
            }
            md.push('>');
            append_md_literal(&mut md, line);
        }
        if expandable {
            md.push_str("||");
        }
        append_md_literal(&mut md, &suffix);
        assert_eq!(renderer.as_markdown(), md, "MarkdownV2; offset={offset} length={length} expandable={expandable}");
    }
});
