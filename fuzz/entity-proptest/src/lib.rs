//! Shrinkable Telegram formatting fixtures for semantic differential tests.
//!
//! The generator produces a conservative subset of Bot API entity structures,
//! not arbitrary Markdown or HTML. See the README for the coverage boundary.

use std::cmp::Reverse;

use proptest::{collection::vec, prelude::*};
use teloxide_core::types::{CustomEmojiId, MessageEntity, MessageEntityKind as Kind, User, UserId};

/// Plain text and its entities, in UTF-16 coordinates.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FormattedText {
    pub text: String,
    pub entities: Vec<MessageEntity>,
}

#[derive(Clone, Debug)]
enum Inline {
    Text(String),
    Link(String, &'static str),
    Mention(String, u16),
    Emoji,
    Time,
    Style(usize, Vec<Self>),
}

#[derive(Clone, Debug)]
enum Block {
    Inline(Vec<Inline>),
    Code(String),
    Pre(String, Option<&'static str>),
    Quote(Vec<Inline>, bool),
}

fn text() -> BoxedStrategy<String> {
    // All fragments are nonempty and have no leading/trailing whitespace.
    // Include escaped punctuation, combining marks, CJK and surrogate pairs.
    vec(
        prop_oneof![
            Just("a"),
            Just("Я"),
            Just("中"),
            Just("e\u{301}"),
            Just("😀"),
            Just("👩\u{200d}💻"),
            Just("_"),
            Just("*"),
            Just("["),
            Just("]"),
            Just("("),
            Just(")"),
            Just("\\"),
            Just("`"),
            Just("~"),
            Just(">"),
            Just("#"),
            Just("+"),
            Just("-"),
            Just("="),
            Just("|"),
            Just("{"),
            Just("}"),
            Just("."),
            Just("!"),
            Just("<"),
            Just("&"),
            Just("?"),
            Just("$"),
            Just("\""),
        ],
        1..=4,
    )
    .prop_map(|parts| parts.concat())
    .boxed()
}

fn inline(payloads: bool) -> BoxedStrategy<Inline> {
    let plain = text().prop_map(Inline::Text);
    let leaf = if payloads {
        prop_oneof![
            5 => plain,
            2 => (text(), prop::sample::select(vec![
                "https://example.com/",
                "https://example.com/a(b)?x=1&y=2",
                "https://example.com/percent%20encoded",
            ])).prop_map(|(label, url)| Inline::Link(label, url)),
            1 => (text(), 1u16..=1000).prop_map(|(label, id)| Inline::Mention(label, id)),
            1 => Just(Inline::Emoji),
            1 => Just(Inline::Time),
        ]
        .boxed()
    } else {
        plain.boxed()
    };
    leaf.prop_recursive(3, 12, 2, |child| {
        (0usize..5, vec(child, 1..=2)).prop_map(|(style, children)| Inline::Style(style, children))
    })
    .boxed()
}

fn block() -> BoxedStrategy<Block> {
    prop_oneof![
        6 => vec(inline(true), 1..=3).prop_map(Block::Inline),
        1 => text().prop_map(Block::Code),
        1 => (text(), prop_oneof![Just(None), Just(Some("rust")), Just(Some("python"))])
            .prop_map(|(body, lang)| Block::Pre(body, lang)),
        2 => (vec(inline(false), 1..=3), any::<bool>())
            .prop_map(|(lines, expandable)| Block::Quote(lines, expandable)),
    ]
    .boxed()
}

/// Generates nonempty text with valid non-crossing entity spans.
///
/// Shrinking changes the tree, then recomputes all offsets and lengths.
/// The depth, fan-out and leaf lengths are bounded. This covers a subset of
/// legal Bot API formatting, not every server-accepted entity combination.
#[must_use]
pub fn formatted_text() -> BoxedStrategy<FormattedText> {
    // At most 4 * 3 * 2^3 leaves of at most 20 UTF-16 units each,
    // plus bounded separators: comfortably below the 4096-unit test limit.
    vec(block(), 1..=4).prop_map(materialize).boxed()
}

struct Builder {
    case: FormattedText,
    offset: usize,
}

impl Builder {
    fn new() -> Self {
        Self { case: FormattedText { text: String::new(), entities: Vec::new() }, offset: 0 }
    }

    fn push(&mut self, text: &str) {
        self.case.text.push_str(text);
        // Independent expected coordinates: count standard-library UTF-16
        // units as text is appended, never call the production range mapper.
        self.offset += text.encode_utf16().count();
    }

    fn entity(&mut self, kind: Kind, body: impl FnOnce(&mut Self)) {
        let start = self.offset;
        let index = self.case.entities.len();
        self.case.entities.push(MessageEntity::new(kind, start, 0));
        body(self);
        self.case.entities[index].length = self.offset - start;
    }

    fn sequence(&mut self, nodes: Vec<Inline>, styles: u8, separator: &str) {
        for (index, node) in nodes.into_iter().enumerate() {
            if index != 0 {
                self.push(separator);
            }
            self.inline(node, styles);
        }
    }

    fn inline(&mut self, node: Inline, styles: u8) {
        match node {
            Inline::Text(text) => self.push(&text),
            Inline::Link(text, url) => {
                self.entity(Kind::TextLink { url: url.parse().expect("static URL") }, |out| {
                    out.push(&text);
                });
            }
            Inline::Mention(label, id) => {
                let user = User {
                    id: UserId(u64::from(id)),
                    is_bot: false,
                    first_name: "Fixture".to_owned(),
                    last_name: None,
                    username: None,
                    language_code: None,
                    is_premium: false,
                    added_to_attachment_menu: false,
                };
                self.entity(Kind::TextMention { user }, |out| out.push(&label));
            }
            Inline::Emoji => {
                self.entity(
                    Kind::CustomEmoji {
                        custom_emoji_id: CustomEmojiId("5368324170671202286".into()),
                    },
                    |out| out.push("👍"),
                );
            }
            Inline::Time => {
                self.entity(
                    Kind::DateTime {
                        unix_time: Some(1_647_531_900),
                        date_time_format: Some("wDT".into()),
                    },
                    |out| out.push("tomorrow"),
                );
            }
            Inline::Style(choice, children) => {
                // Pick from styles not already present on this path. This
                // remains valid even when a shrink changes an outer style.
                let count = styles.count_ones() as usize;
                if count == 0 {
                    self.sequence(children, styles, " ");
                    return;
                }
                let index = (0..5)
                    .filter(|&i| styles & (1u8 << i) != 0)
                    .nth(choice % count)
                    .expect("nonempty style mask");
                let kind =
                    [Kind::Bold, Kind::Italic, Kind::Underline, Kind::Strikethrough, Kind::Spoiler]
                        [index]
                        .clone();
                self.entity(kind, |out| out.sequence(children, styles & !(1u8 << index), " "));
            }
        }
    }

    fn block(&mut self, block: Block) {
        const STYLES: u8 = 0b11111;
        match block {
            Block::Inline(nodes) => self.sequence(nodes, STYLES, " "),
            Block::Code(text) => self.entity(Kind::Code, |out| out.push(&text)),
            Block::Pre(text, language) => {
                self.entity(Kind::Pre { language: language.map(str::to_owned) }, |out| {
                    out.push(&text);
                });
            }
            Block::Quote(lines, expandable) => {
                let kind = if expandable { Kind::ExpandableBlockquote } else { Kind::Blockquote };
                self.entity(kind, |out| out.sequence(lines, STYLES, "\n"));
            }
        }
    }
}

fn materialize(blocks: Vec<Block>) -> FormattedText {
    let mut out = Builder::new();
    for (index, block) in blocks.into_iter().enumerate() {
        if index != 0 {
            // A plain line between blocks avoids accidental merging of
            // consecutive quotes and provides a boundary for code blocks.
            out.push("\nseparator\n");
        }
        out.block(block);
    }
    // Outer spans first; stable order preserves the tree's order for ties.
    out.case.entities.sort_by_key(|e| (e.offset, Reverse(e.length)));
    out.case
}

#[cfg(test)]
mod tests {
    use proptest::{strategy::ValueTree, test_runner::TestRunner};

    use super::*;

    fn style(kind: &Kind) -> bool {
        matches!(
            kind,
            Kind::Bold | Kind::Italic | Kind::Underline | Kind::Strikethrough | Kind::Spoiler
        )
    }

    fn code(kind: &Kind) -> bool {
        matches!(kind, Kind::Code | Kind::Pre { .. })
    }

    fn assert_valid(case: &FormattedText) {
        // Check the ranges independently of the production mapper and the
        // builder's incremental counter.
        let mut boundaries = vec![0];
        for ch in case.text.chars() {
            boundaries.push(boundaries.last().unwrap() + ch.len_utf16());
        }
        assert!(!case.text.is_empty());
        assert!(case.entities.windows(2).all(|pair| {
            (pair[0].offset, Reverse(pair[0].length)) <= (pair[1].offset, Reverse(pair[1].length))
        }));
        assert!(case.text.encode_utf16().count() <= 4096);

        for (i, a) in case.entities.iter().enumerate() {
            let end = a.offset + a.length;
            assert!(a.length > 0);
            assert!(boundaries.binary_search(&a.offset).is_ok());
            assert!(boundaries.binary_search(&end).is_ok());
            for b in &case.entities[i + 1..] {
                let b_end = b.offset + b.length;
                if a.offset >= b_end || b.offset >= end {
                    continue;
                }
                assert!(
                    (a.offset <= b.offset && end >= b_end)
                        || (b.offset <= a.offset && b_end >= end),
                    "crossing entities: {a:?}, {b:?}"
                );
                assert!(!code(&a.kind) && !code(&b.kind));
                assert!(style(&a.kind) || style(&b.kind));
                assert_ne!(std::mem::discriminant(&a.kind), std::mem::discriminant(&b.kind));
            }
        }
    }

    proptest! {
        #[test]
        fn generated_cases_obey_structural_rules(case in formatted_text()) {
            assert_valid(&case);
        }
    }

    #[test]
    fn shrink_preserves_structural_rules() {
        let mut runner = TestRunner::deterministic();
        for _ in 0..32 {
            let mut tree = formatted_text().new_tree(&mut runner).unwrap();
            assert_valid(&tree.current());
            for _ in 0..128 {
                if !tree.simplify() {
                    break;
                }
                assert_valid(&tree.current());
            }
        }
    }

    #[test]
    fn astral_and_coextensive_spans() {
        let case = materialize(vec![Block::Inline(vec![
            Inline::Text("😀".to_owned()),
            Inline::Style(0, vec![Inline::Style(0, vec![Inline::Emoji])]),
        ])]);
        assert_eq!(case.text, "😀 👍");
        assert_eq!(case.entities[0], MessageEntity::bold(3, 2));
        assert_eq!(case.entities[1], MessageEntity::italic(3, 2));
        assert!(matches!(case.entities[2].kind, Kind::CustomEmoji { .. }));
        assert_eq!((case.entities[2].offset, case.entities[2].length), (3, 2));
        assert_valid(&case);
    }
    #[test]
    fn text_mention_keeps_user_id_and_astral_range() {
        let case = materialize(vec![Block::Inline(vec![
            Inline::Text("😀".to_owned()),
            Inline::Mention("x🦀".to_owned(), 42),
        ])]);
        assert_eq!(case.text, "😀 x🦀");
        let [entity] = case.entities.as_slice() else { panic!("expected exactly one mention") };
        assert_eq!((entity.offset, entity.length), (3, 3));
        assert!(matches!(&entity.kind, Kind::TextMention { user } if user.id == UserId(42)));
        assert_valid(&case);
    }
}
