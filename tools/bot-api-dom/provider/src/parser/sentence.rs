use super::{ParseError, TypeParsingUnit};
use crate::dom::{node::Text, Node};
use crate::parser::ElementExt;
use ego_tree::NodeRef;
use itertools::Itertools;
use logos::Logos;
use std::{mem, ops::Index, ptr, slice::SliceIndex};

#[derive(Debug, PartialEq, Eq, Copy, Clone)]
pub enum Pattern {
    ReturnType,
    MinMax,
    OneOf,
}

impl Pattern {
    fn parts(self) -> Vec<SearcherPattern> {
        match self {
            Pattern::ReturnType => vec![
                SearcherPattern::default().by_word("On").by_word("success"),
                SearcherPattern::default().by_word("returns").by_word("a"),
                SearcherPattern::default().by_word("Returns").by_word("an"),
                SearcherPattern::default().by_word("Returns"),
            ],
            Pattern::MinMax => vec![
                SearcherPattern::default()
                    .by_word("Values")
                    .by_word("between"),
                SearcherPattern::default()
                    .by_word("characters")
                    .with_offset(-2),
            ],
            Pattern::OneOf => {
                vec![
                    SearcherPattern::default()
                        .by_word("Can")
                        .by_word("be")
                        .by_word("available")
                        .exclude(),
                    SearcherPattern::default().by_word("either"),
                    SearcherPattern::default().by_word("One").by_word("of"),
                    SearcherPattern::default().by_word("one").by_word("of"),
                    SearcherPattern::default().by_word("Can").by_word("be"),
                    SearcherPattern::default()
                        .by_word("can")
                        .by_word("be")
                        .by_quotes()
                        .with_offset(-1),
                    SearcherPattern::default()
                        .by_quotes()
                        .by_word("or")
                        .by_quotes()
                        .with_offset(-4),
                    SearcherPattern::default().by_word("Choose").by_word("one"),
                ]
            }
        }
    }
}

#[derive(Debug, Default)]
struct SearcherPattern {
    parts: Vec<SearchBy>,
    offset: isize,
    exclude: bool,
}

impl SearcherPattern {
    fn by_word<T: Into<String>>(mut self, inner: T) -> Self {
        self.parts.push(SearchBy::word(inner));
        self
    }


    fn by_quotes(mut self) -> Self {
        self.parts.push(SearchBy::quotes());
        self
    }

    /// Useful for partial matching
    fn with_offset(mut self, offset: isize) -> Self {
        self.offset = offset;
        self
    }

    fn exclude(mut self) -> Self {
        self.exclude = true;
        self
    }
}

impl PartialEq<&[Part]> for SearcherPattern {
    fn eq(&self, other: &&[Part]) -> bool {
        self.parts == *other
    }
}

#[derive(Debug, Clone, Logos, Eq, PartialEq)]
#[logos(skip r"[ ]")]
#[logos(skip "\n")]
enum SentenceLexer {
    #[regex(r"\.[A-Z][A-Z\d]{2,}")]
    FileExt,
    #[regex(r#"[^, "“”\(\)\.\n]+"#)]
    Word,
    #[token(".")]
    Dot,
    #[token(",")]
    Comma,
    #[token("\"")]
    #[token("“")]
    #[token("”")]
    /// In case line break between text and tag
    Quote,
    #[token("(")]
    LParen,
    #[token(")")]
    RParen,
}

#[derive(Debug)]
pub(crate) struct Sentences {
    inner: Vec<Sentence>,
}

impl Sentences {
    pub(crate) fn parse(text: &str) -> Self {
        let tree = ego_tree::tree! {
            Node::Document => {
                Node::Text(Text {
                    text: text.to_owned(),
                })
            }
        };

        let sentences = parse_node(tree.root()).unwrap();
        Self { inner: sentences }
    }

    pub fn find(&self, words: &[&str]) -> Option<&SentenceRef> {
        self.inner.iter().find_map(|sentence| {
            sentence.parts.windows(words.len()).find_map(|window| {
                if window == words {
                    Some(sentence.as_ref())
                } else {
                    None
                }
            })
        })
    }

    pub(crate) fn find_and_crop(&self, words: &[&str]) -> Option<&SentenceRef> {
        self.inner.iter().find_map(|sentence| {
            sentence
                .parts
                .windows(words.len())
                .position(|window| window == words)
                .map(|pos| &sentence[pos..])
        })
    }
}

#[derive(Debug, Clone, Hash, Default, PartialEq, Eq)]
pub struct Part {
    inner: String,
    has_quotes: bool,
    kind: PartKind,
    preceded_by_comma: bool,
}

impl Part {
    fn new(inner: String) -> Self {
        Self {
            inner,
            ..Self::default()
        }
    }

    fn link(inner: String, link: String) -> Self {
        Self {
            inner,
            kind: PartKind::Link(link),
            ..Self::default()
        }
    }

    fn italic(inner: String) -> Self {
        Self {
            inner,
            kind: PartKind::Italic,
            ..Self::default()
        }
    }

    fn code(inner: String) -> Self {
        Self {
            inner,
            kind: PartKind::Code,
            ..Self::default()
        }
    }

    fn bold(inner: String) -> Self {
        Self {
            inner,
            kind: PartKind::Bold,
            ..Self::default()
        }
    }

    fn with_quotes(mut self, has_quotes: bool) -> Self {
        self.has_quotes = has_quotes;
        self
    }

    fn with_comma_before(mut self, preceded_by_comma: bool) -> Self {
        self.preceded_by_comma = preceded_by_comma;
        self
    }

    pub fn preceded_by_comma(&self) -> bool {
        self.preceded_by_comma
    }

    pub fn is_value_token(&self) -> bool {
        self.has_quotes
            || matches!(
                self.kind,
                PartKind::Italic | PartKind::Code | PartKind::Bold | PartKind::Link(_)
            )
    }

    pub fn has_quotes(&self) -> bool {
        self.has_quotes
    }

    pub fn is_italic(&self) -> bool {
        matches!(self.kind, PartKind::Italic)
    }

    pub fn as_inner(&self) -> &String {
        &self.inner
    }
}

impl PartialEq<&str> for Part {
    fn eq(&self, other: &&str) -> bool {
        self.inner == *other
    }
}

#[derive(Debug, Clone, Hash, PartialEq, Eq, Default)]
enum PartKind {
    #[default]
    Word,
    Link(String),
    Bold,
    Italic,
    Code,
}

#[derive(Debug, Clone, PartialEq)]
enum SearchBy {
    Word(String),
    Quotes,
}

impl SearchBy {
    fn word<T: Into<String>>(inner: T) -> Self {
        Self::Word(inner.into())
    }


    fn quotes() -> Self {
        Self::Quotes
    }
}

impl PartialEq<Part> for SearchBy {
    fn eq(&self, other: &Part) -> bool {
        match self {
            SearchBy::Word(inner) => other.inner == *inner,
            SearchBy::Quotes => other.has_quotes,
        }
    }
}

impl PartialEq<&str> for SearchBy {
    fn eq(&self, other: &&str) -> bool {
        match self {
            SearchBy::Word(s) => s == other,
            _ => false,
        }
    }
}

#[derive(Debug, Hash, PartialEq, Eq)]
pub struct Sentence {
    parts: Vec<Part>,
}

impl<I> Index<I> for Sentence
where
    I: SliceIndex<[Part], Output = [Part]>,
{
    type Output = SentenceRef;

    fn index(&self, index: I) -> &Self::Output {
        &self.as_ref()[index]
    }
}

impl AsRef<SentenceRef> for Sentence {
    fn as_ref(&self) -> &SentenceRef {
        unsafe { &*(self.parts.as_slice() as *const [Part] as *const SentenceRef) }
    }
}

#[derive(Debug)]
pub struct SentenceRef {
    parts: [Part],
}

impl SentenceRef {
    pub(crate) fn from_part(part: &Part) -> &Self {
        unsafe { &*(ptr::slice_from_raw_parts(part as *const Part, 1) as *const SentenceRef) }
    }

    pub(crate) fn len(&self) -> usize {
        self.parts.len()
    }

    pub(crate) fn starts_with(&self, words: &[&str]) -> bool {
        self.parts
            .get(..words.len())
            .map(|slice| slice.iter().zip(words).all(|(l, &r)| l.inner == r))
            .unwrap_or(false)
    }

    pub(crate) fn contains(&self, words: &[&str]) -> bool {
        self.parts.windows(words.len()).any(|parts| parts == words)
    }

    pub fn parts(&self) -> &[Part] {
        &self.parts
    }
}

impl<I> Index<I> for SentenceRef
where
    I: SliceIndex<[Part], Output = [Part]>,
{
    type Output = SentenceRef;

    fn index(&self, index: I) -> &Self::Output {
        unsafe { &*(&self.parts[index] as *const [Part] as *const SentenceRef) }
    }
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
enum QuoteState {
    Left,
    Right,
    None,
}

impl QuoteState {
    fn next_state(self) -> Self {
        match self {
            QuoteState::Left => QuoteState::Right,
            QuoteState::Right => QuoteState::None,
            QuoteState::None => QuoteState::Left,
        }
    }
}

fn descendant_text(node: NodeRef<Node>) -> String {
    let mut out = String::new();
    // Document-order iterative DFS (children pushed reversed so
    // popping yields source order).
    let mut stack: Vec<NodeRef<Node>> = vec![node];
    while let Some(n) = stack.pop() {
        if let Node::Text(t) = n.value() {
            // Separate words split by markup (<br>, <span>) with a
            // space instead of merging them ("highquality").
            let need_space = out.chars().last().is_some_and(|c| c.is_alphanumeric())
                && t.text.chars().next().is_some_and(|c| c.is_alphanumeric());
            if need_space {
                out.push(' ');
            }
            out.push_str(&t.text);
            continue;
        }
        let children: Vec<NodeRef<Node>> = n.children().collect();
        for child in children.into_iter().rev() {
            stack.push(child);
        }
    }
    out
}

pub(crate) fn parse_node(elem: NodeRef<Node>) -> Result<Vec<Sentence>, ParseError> {
    parse_node_depth(elem, 0)
}

fn parse_node_depth(
    elem: NodeRef<Node>,
    _depth: usize,
) -> Result<Vec<Sentence>, ParseError> {
    let mut sentences = vec![];
    let mut parts = vec![];
    let mut quote = QuoteState::None;
    let mut quote_part_start = 0;
    let mut paren = false;
    let mut pending_comma = false;

    macro_rules! lex_text_into {
        ($owned:expr) => {{
            let text_owned: String = $owned;
            let text_str: &str = &text_owned;
            let lexer = SentenceLexer::lexer(text_str);
            for (token, span) in lexer.spanned() {
                let lexeme = &text_str[span.start..span.end];
                let token = match token {
                    Ok(token) => token,
                    Err(()) => {
                        return Err(ParseError::Lexer {
                            lexeme: lexeme.to_string(),
                            input: text_str.to_string(),
                            span,
                        });
                    }
                };
                match token {
                    SentenceLexer::Comma => {
                        pending_comma = true;
                    }
                    SentenceLexer::FileExt => {
                        parts.push(
                            Part::new(lexeme.to_string())
                                .with_comma_before(pending_comma),
                        );
                        pending_comma = false;
                    }
                    SentenceLexer::Word if !paren => {
                        parts.push(
                            Part::new(lexeme.to_string())
                                .with_comma_before(pending_comma),
                        );
                        pending_comma = false;
                    }
                    SentenceLexer::Dot if !paren && quote != QuoteState::Left => {
                        pending_comma = false;
                        sentences.push(Sentence {
                            parts: mem::take(&mut parts),
                        });
                    }
                    SentenceLexer::Quote if !paren => {
                        quote = quote.next_state();
                        match quote {
                            QuoteState::Left => {
                                quote_part_start = parts.len();
                            }
                            QuoteState::Right => {
                                let comma_before = parts
                                    .get(quote_part_start)
                                    .map(|p| p.preceded_by_comma)
                                    .unwrap_or(false);
                                let part = parts
                                    .drain(quote_part_start..)
                                    .map(|part| part.inner)
                                    .join(" ");
                                parts.push(
                                    Part::new(part)
                                        .with_quotes(true)
                                        .with_comma_before(comma_before),
                                );
                                pending_comma = false;
                                quote_part_start = 0;
                                quote = QuoteState::None;
                            }
                            QuoteState::None => unreachable!(),
                        }
                    }
                    SentenceLexer::LParen => {
                        paren = true;
                        pending_comma = false;
                    }
                    SentenceLexer::RParen => {
                        paren = false;
                        pending_comma = false;
                    }
                    _ => continue,
                }
            }
        }};
    }
    macro_rules! walk_into {
        ($root:expr) => {{
            let mut stack: Vec<NodeRef<Node>> = $root
                .children()
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            while let Some(n) = stack.pop() {
                match n.value() {
                    Node::Text(t) => {
                        let owned = t.text.clone();
                        lex_text_into!(owned);
                    }
                    Node::Element(e) => match e.name() {
                        "code" => {
                            parts.push(
                                Part::code(descendant_text(n))
                                    .with_comma_before(pending_comma),
                            );
                            pending_comma = false;
                        }
                        "em" => {
                            parts.push(
                                Part::italic(descendant_text(n))
                                    .with_comma_before(pending_comma),
                            );
                            pending_comma = false;
                        }
                        "strong" => {
                            parts.push(
                                Part::bold(descendant_text(n))
                                    .with_comma_before(pending_comma),
                            );
                            pending_comma = false;
                        }
                        "a" => {
                            let text = descendant_text(n);
                            let part = match e.a_href() {
                                Ok(link) => Part::link(text, link.to_string()),
                                Err(_) => Part::new(text),
                            };
                            parts.push(part.with_comma_before(pending_comma));
                            pending_comma = false;
                        }
                        "img" => {
                            parts.push(Part::new(e.attr("alt").unwrap_or("").to_string()))
                        }
                        "br" => {}
                        _ => {
                            let ch: Vec<NodeRef<Node>> = n.children().collect();
                            for c in ch.into_iter().rev() {
                                stack.push(c);
                            }
                        }
                    },
                    _ => {}
                }
            }
        }};
    }


    for node in elem.children() {
        match node.value() {
            Node::Text(text) => {
                lex_text_into!(text.text.clone());
            }
            Node::Element(elem) if matches!(elem.name(), "li" | "ul" | "ol") => {
                // List content is walked inline with the current
                // quote/paren state and inline-element kinds
                // preserved: a quoted value spanning an <li> stays
                // one quoted part, <code>/<a> items in a <ul> stay
                // value tokens, and words split by <br>/<span> are
                // not merged.
                walk_into!(node);
            }
            Node::Element(elem) if !paren => {
                let text = (!descendant_text(node).is_empty())
                    .then(|| descendant_text(node));

                let part = match (elem.name(), text) {
                    ("a", Some(text)) => match elem.a_href() {
                        Ok(link) => Some(Part::link(text, link.to_string())),
                        // A link without href degrades to its text
                        // instead of aborting the whole parse.
                        Err(_) => Some(Part::new(text)),
                    },
                    ("a", None) => match elem.a_href() {
                        Ok(link) => Some(Part::new(link.to_string())),
                        Err(_) => None,
                    },
                    ("em", Some(text)) => Some(Part::italic(text)),
                    ("code", Some(text)) => Some(Part::code(text)),
                    ("strong", Some(text)) => Some(Part::bold(text)),
                    ("img", _) => {
                        let alt = elem.attr("alt").unwrap_or("");
                        Some(Part::new(alt.to_string()).with_quotes(quote == QuoteState::Left))
                    }
                    ("br", _) => None,
                    // Container tags (div/span/section/...): walk
                    // children inline instead of dropping the
                    // subtree ("<div><ul>...</ul></div>").
                    _ => {
                        walk_into!(node);
                        None
                    }
                };
                if let Some(part) = part {
                    parts.push(part.with_comma_before(pending_comma));
                    pending_comma = false;
                }
            }
            _ => continue,
        }
    }

    if !parts.is_empty() {
        sentences.push(Sentence { parts });
    }

    Ok(sentences)
}

pub fn parse_type_custom<E, T>(
    pattern: Pattern,
    text: TypeParsingUnit,
    extractor: E,
) -> Result<Option<T>, ParseError>
where
    E: Fn(&SentenceRef) -> Option<T>,
{
    let mut sentences = text.sentences()?;
    let mut result = None;
    let patterns = pattern.parts();

    // Ignore the first sentence if it's not the only one and we are looking for a return type
    if pattern == Pattern::ReturnType && sentences.len() > 1 {
        sentences.remove(0);
    }

    'sentences: for sentence in &sentences {
        // OneOf extraction scope ends where an example or suffix
        // clause begins ("for example, …", "must end with …"):
        // enumerations before the clause survive, clause contents
        // are never harvested. Computed on the full sentence before
        // any pattern offset is applied.
        let one_of_cut = if pattern == Pattern::OneOf {
            let parts = &sentence.parts;
            let mut cut = parts.len();
            for i in 0..parts.len().saturating_sub(1) {
                if (parts[i].as_inner() == "for" && parts[i + 1].as_inner() == "example")
                    || (parts[i].as_inner() == "end" && parts[i + 1].as_inner() == "with")
                {
                    cut = i;
                    break;
                }
            }
            cut
        } else {
            sentence.parts.len()
        };
        for pattern in &patterns {
            for (word_idx, words) in sentence.parts.windows(pattern.parts.len()).enumerate() {
                if word_idx >= one_of_cut {
                    continue;
                }
                if *pattern == words {
                    if pattern.exclude {
                        continue 'sentences;
                    }

                    // Extraction window starts at the computed offset
                    // but never before the sentence start: when the
                    // backtracking offset would cross the start, the
                    // window itself (starting at word_idx) is the
                    // extraction site. Offsets past the sentence end
                    // are not valid extraction sites.
                    let offset_signed = word_idx as isize
                        + pattern.parts.len() as isize
                        + pattern.offset;
                    if offset_signed as usize > sentence.parts.len() && offset_signed > 0 {
                        continue;
                    }
                    let offset = offset_signed.max(0) as usize;
                    if offset > one_of_cut {
                        continue;
                    }

                    let sentence = &sentence[offset..one_of_cut];
                    result = Some(sentence);
                    break 'sentences;
                }
            }
        }
    }

    Ok(result.and_then(extractor))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentence_lexer_quote_and_words() {
        let mut sentence = SentenceLexer::lexer("\" base quote");
        assert_eq!(sentence.next(), Some(Ok(SentenceLexer::Quote)));
        assert_eq!(sentence.next(), Some(Ok(SentenceLexer::Word)));
        assert_eq!(sentence.next(), Some(Ok(SentenceLexer::Word)));
    }

    #[test]
    fn sentence_parser_parentheses_ignored() {
        let sentences = Sentences::parse("Hello (really?), world!");
        itertools::assert_equal(
            sentences.inner[0].parts.iter().map(|part| part.as_inner()),
            vec!["Hello", "world!"],
        );
    }

    #[test]
    fn sentence_parser_one_word() {
        let sentences = Sentences::parse("One");
        assert_eq!(sentences.inner.len(), 1);
        assert_eq!(sentences.inner[0].parts.len(), 1);
        assert_eq!(sentences.inner[0].parts[0], "One");
    }

    #[test]
    fn sentence_parser_parts() {
        let sentences = Sentences::parse(
            r#"Emoji on which the dice throw animation is based. Currently, must be one of “🎲”, “🎯”, “🏀”, “⚽”, or “🎰”. Dice can have values 1-6 for “🎲” and “🎯”, values 1-5 for “🏀” and “⚽”, and values 1-64 for “🎰”. Defaults to “🎲”."#,
        );
        assert_eq!(sentences.inner.len(), 4);
        assert_eq!(sentences.inner[0].parts.len(), 9);
        assert_eq!(sentences.inner[1].parts.len(), 11);
        assert_eq!(sentences.inner[2].parts.len(), 20);
        assert_eq!(sentences.inner[3].parts.len(), 3);
    }

    #[test]
    fn sentence_parser_quotes() {
        let sentences = Sentences::parse(
            r#"The section of the user's Telegram Passport which has the issue, one of “passport”, “driver_license”, “identity_card”, “internal_passport”."#,
        );
        assert_eq!(
            sentences
                .inner
                .into_iter()
                .next()
                .unwrap()
                .parts
                .into_iter()
                .filter(|part| part.has_quotes)
                .map(|part| part.inner)
                .collect::<Vec<String>>(),
            vec![
                "passport",
                "driver_license",
                "identity_card",
                "internal_passport"
            ]
        );
    }
}
