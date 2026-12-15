mod sentence;

use crate::dom::{node::Element, ElementRef, Node};
use crate::{
    extractor::{
        Extracted, RawArgument, RawDescription, RawField, RawMethod, RawObject, RawObjectData,
    },
    parser::sentence::Sentence,
    util::{ElementRefExt, StrExt},
    BOT_API_DOCS_URL,
};
use chrono::NaiveDate;
use ego_tree::iter::Edge;
use itertools::Itertools;
use logos::Span;
use semver::Version;
use sentence::{Pattern, SentenceRef, Sentences};
use std::{num::ParseIntError, ops::Deref, str::ParseBoolError};

type Result<T, E = ParseError> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("Invalid Required: {0}")]
    InvalidRequired(String),
    #[error("Failed to extract type from description: {0:?}")]
    TypeExtractionFailed(String),
    #[error("chrono: {0}")]
    ChronoParse(
        #[from]
        #[source]
        chrono::ParseError,
    ),
    #[error("Missing `href` attribute")]
    MissingHref,
    #[error("Invalid docs fragment: {0:?}")]
    InvalidFragment(String),
    #[error("Missing `alt` attribute")]
    MissingAlt,
    #[error("SemVer: {0}")]
    SemVer(
        #[from]
        #[source]
        semver::Error,
    ),
    #[error("Integer parsing: {0}")]
    ParseInt(
        #[from]
        #[source]
        ParseIntError,
    ),
    #[error("Boolean parsing: {0}")]
    ParseBool(
        #[from]
        #[source]
        ParseBoolError,
    ),
    #[error("Lexer error: {lexeme:?} ({span:?}) in {input:?}")]
    Lexer {
        input: String,
        lexeme: String,
        span: Span,
    },
}

pub fn parse(raw: Extracted) -> Result<Parsed> {
    let recent_changes = NaiveDate::parse_from_str(&raw.recent_changes, "%B %e, %Y")?;
    let version = parse_version(raw.version)?;
    let mut diagnostics = Vec::new();
    let mut objects = Vec::new();
    for raw_object in raw.objects {
        let (object, mut diags) = parse_object(raw_object)?;
        diagnostics.append(&mut diags);
        objects.push(object);
    }
    let mut methods = Vec::new();
    for raw_method in raw.methods {
        let (method, mut diags) = parse_method(raw_method)?;
        diagnostics.append(&mut diags);
        methods.push(method);
    }

    Ok(Parsed {
        recent_changes,
        version,
        methods,
        objects,
        diagnostics,
    })
}

fn parse_version(version: ElementRef) -> Result<Version> {
    let version = version
        .plain_text()
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .collect::<String>()
        .trim_end_matches('.')
        .to_string()
        + ".0";
    Ok(Version::parse(&version)?)
}

fn parse_object(raw_object: RawObject) -> Result<(Object, Vec<SemanticDiagnostic>)> {
    let name = raw_object.name.heading_text();
    let description = raw_object.description.plain_text();
    let mut diags_for_object: Vec<SemanticDiagnostic> = Vec::new();
    let data = match raw_object.data {
        RawObjectData::Fields(fields) if !fields.is_empty() => {
            let mut field_diags = Vec::new();
            let mut out_fields = Vec::new();
            for f in fields {
                let (field, mut diags) = parse_field(f)?;
                field_diags.append(&mut diags);
                out_fields.push(field);
            }
            diags_for_object = field_diags;
            ObjectData::Fields(out_fields)
        }
        RawObjectData::Fields(_) => ObjectData::Unknown,
        RawObjectData::Elements(elements) => {
            let mut items: Vec<Type> = Vec::new();
            // Prose alternatives before the object listing, e.g.
            // RichText: "either a String for plain text, an Array of
            // RichText, or any of the following types:" — preserve
            // them in prose order instead of dropping them.
            // Position-based and case-insensitive, gated on the
            // "any of the following types" marker so unrelated
            // prose mentioning either alternative is not sniffed.
            {
                let lower = description.to_ascii_lowercase();
                // Marker must be the exact phrase followed by ':'
                // ("any of the following types:"), not a substring
                // of a longer word ("typesetting").
                let marker_ok = lower.find("any of the following types").filter(|&m| {
                    let after = &lower[m + "any of the following types".len()..];
                    after.trim_start().starts_with(':')
                });
                if let Some(marker) = marker_ok.filter(|_| lower[..].contains("either")) {
                    let pre = &lower[..marker];
                    let seg = pre;
                    let word_pos = |needle: &str| -> Option<usize> {
                        seg.match_indices(needle).find(|(i, _)| {
                            let before_ok = *i == 0
                                || !seg.as_bytes()[i - 1].is_ascii_alphanumeric();
                            let after = i + needle.len();
                            let after_ok = after >= seg.len()
                                || !seg.as_bytes()[after].is_ascii_alphanumeric();
                            before_ok && after_ok
                        }).map(|(i, _)| i)
                    };
                    let mut found: Vec<(usize, Type)> = Vec::new();
                    if let Some(pos) = word_pos("string") {
                        found.push((pos, Type::new("String")));
                    }
                    let array_pat = format!("array of {}", name.to_ascii_lowercase());
                    if let Some(pos) = word_pos(&array_pat) {
                        found.push((
                            pos,
                            Type::Array(Box::new(Type::Object(name.clone()))),
                        ));
                    }
                    found.sort_by_key(|(pos, _)| *pos);
                    let sniffed: Vec<Type> = found.into_iter().map(|(_, ty)| ty).collect();
                    items.extend(sniffed.clone());
                }
            }
            let sniffed_len = items.len();
            let sniffed: Vec<Type> = items[..sniffed_len].to_vec();
            items.extend(
                elements
                    .into_iter()
                    .map(|elem| elem.plain_text())
                    .map(|s| Type::new(&s))
                    .filter(|ty| !sniffed.contains(ty)),
            );
            ObjectData::Elements(items)
        }
    };
    let docs_link = match raw_object.name.a_href().and_then(make_url_from_fragment) {
        Ok(url) => url,
        Err(e) => {
            diags_for_object.push(SemanticDiagnostic {
                kind: "invalid-docs-link",
                field: String::new(),
                owner: String::new(),
                message: format!("object heading link unusable ({e}); kept empty"),
            });
            String::new()
        }
    };
    for d in &mut diags_for_object {
        d.owner = name.clone();
    }
    Ok((Object {
        name,
        description_md: markdown_of_description(&raw_object.description),
        description_links: links_of_description(&raw_object.description),
        description,
        data,
        docs_link,
    }, diags_for_object))
}

fn parse_field(raw_field: RawField) -> Result<(Field, Vec<SemanticDiagnostic>)> {
    let plain_description = raw_field.description.plain_text();
    let required = !plain_description.starts_with("Optional.");
    let (kind, mut diags) = Type::new_with_description(
        &raw_field.kind,
        TypeParsingUnit::Element(&raw_field.description),
        &raw_field.name,
    )?;
    for d in &mut diags {
        d.field = raw_field.name.clone();
    }

    Ok((Field {
        description_md: markdown_of_element(&raw_field.description),
        links: links_of_element(&raw_field.description),
        name: raw_field.name,
        kind,
        required,
        description: raw_field.description.plain_text(),
    }, diags))
}

fn parse_method(raw_method: RawMethod) -> Result<(Method, Vec<SemanticDiagnostic>)> {
    let name = raw_method.name.heading_text();
    let mut docs_link_diags = Vec::new();
    let docs_link = match raw_method.name.a_href().and_then(make_url_from_fragment) {
        Ok(url) => url,
        Err(e) => {
            docs_link_diags.push(SemanticDiagnostic {
                kind: "invalid-docs-link",
                field: String::new(),
                owner: String::new(),
                message: format!("method heading link unusable ({e}); kept empty"),
            });
            String::new()
        }
    };
    let return_type =
        Type::extract_from_text(TypeParsingUnit::Description(&raw_method.description))?;
    let mut arg_diags = Vec::new();
    let mut args = Vec::new();
    for a in raw_method.args {
        let (arg, mut diags) = parse_argument(a)?;
        arg_diags.append(&mut diags);
        args.push(arg);
    }
    arg_diags.append(&mut docs_link_diags);
    for d in &mut arg_diags {
        d.owner = name.clone();
    }
    Ok((Method {
        description_md: markdown_of_description(&raw_method.description),
        description_links: links_of_description(&raw_method.description),
        name,
        description: raw_method.description.plain_text(),
        args: MethodArgs::new(args),
        return_type,
        docs_link,
    }, arg_diags))
}

fn parse_argument(raw_arg: RawArgument) -> Result<(Argument, Vec<SemanticDiagnostic>)> {
    let (kind, mut diags) = Type::new_with_description(
        &raw_arg.kind,
        TypeParsingUnit::Element(&raw_arg.description),
        &raw_arg.name,
    )?;
    for d in &mut diags {
        d.field = raw_arg.name.clone();
    }
    let required = parse_required(raw_arg.required)?;
    Ok((Argument {
        description_md: markdown_of_element(&raw_arg.description),
        links: links_of_element(&raw_arg.description),
        name: raw_arg.name,
        kind,
        required,
        description: raw_arg.description.plain_text(),
    }, diags))
}

fn parse_required(s: String) -> Result<bool> {
    match s.as_str() {
        "Yes" => Ok(true),
        "Optional" => Ok(false),
        _ => Err(ParseError::InvalidRequired(s)),
    }
}

#[derive(Debug, Clone)]
pub struct Parsed {
    pub recent_changes: NaiveDate,
    pub version: Version,
    pub methods: Vec<Method>,
    pub objects: Vec<Object>,
    pub diagnostics: Vec<SemanticDiagnostic>,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub enum Type {
    Integer {
        default: Option<i64>,
        min: Option<i64>,
        max: Option<i64>,
        one_of: Vec<i64>,
    },
    String {
        default: Option<String>,
        min_len: Option<u64>,
        max_len: Option<u64>,
        one_of: Vec<String>,
        /// Literal discriminator value (`always “x”` in the docs):
        /// the field, when present, is exactly this string. Distinct
        /// from `default`, which only fills absence.
        const_value: Option<String>,
    },
    Bool {
        /// Literal value from a `True` type cell: when present (and
        /// the field is present) the value is exactly this. Distinct
        /// from `default`, which only fills absence. Invariant:
        /// `const_value.is_some()` implies `default.is_none()` —
        /// prose defaults conflicting/agreeing with a const are
        /// diagnosed/dropped at facts-application time, never merged
        /// into the const slot.
        const_value: Option<bool>,
        default: Option<bool>,
    },
    Float,
    Or(Vec<Type>),
    Array(Box<Type>),
    Object(String),
}

fn parse_int_expr(text: &str) -> Option<i64> {
    fn parse_expr(chars: &mut std::iter::Peekable<std::str::Chars<'_>>, depth: usize) -> Option<i64> {
        if depth > 8 {
            return None;
        }
        let mut acc = parse_term(chars, depth)?;
        while chars.peek() == Some(&'+') {
            chars.next();
            acc = acc.checked_add(parse_term(chars, depth)?)?;
        }
        Some(acc)
    }
    fn parse_term(chars: &mut std::iter::Peekable<std::str::Chars<'_>>, depth: usize) -> Option<i64> {
        let mut acc = parse_factor(chars, depth)?;
        while chars.peek() == Some(&'*') {
            chars.next();
            acc = acc.checked_mul(parse_factor(chars, depth)?)?;
        }
        Some(acc)
    }
    fn parse_factor(chars: &mut std::iter::Peekable<std::str::Chars<'_>>, depth: usize) -> Option<i64> {
        match chars.peek() {
            Some('(') => {
                chars.next();
                let v = parse_expr(chars, depth + 1)?;
                if chars.next() != Some(')') {
                    return None;
                }
                Some(v)
            }
            Some(_) => {
                let mut tok = String::new();
                let mut neg = false;
                if chars.peek() == Some(&'-') {
                    chars.next();
                    neg = true;
                }
                while chars.peek().is_some_and(|c| c.is_ascii_digit()) {
                    tok.push(chars.next().unwrap());
                }
                if tok.is_empty() {
                    return None;
                }
                let v: i64 = tok.parse().ok()?;
                Some(if neg { -v } else { v })
            }
            None => None,
        }
    }
    fn skip_ws(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
    }
    // Whitespace between tokens is insignificant, but the term/expr
    // loops above only look at the next char; strip spaces first.
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let mut chars = compact.chars().peekable();
    let v = parse_expr(&mut chars, 0)?;
    if chars.next().is_some() {
        return None;
    }
    let _ = skip_ws;
    Some(v)
}

fn const_enum_segment(text: &str) -> &str {
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b';' {
            return &text[..i];
        }
        if b == b'.' {
            let next = bytes.get(i + 1);
            let decimal = i > 0
                && bytes[i - 1].is_ascii_digit()
                && next.is_some_and(|c| c.is_ascii_digit());
            if !decimal {
                return &text[..i];
            }
        }
    }
    text
}

fn const_enum(text: &str) -> ConstEnum {
    let lower = text.to_ascii_lowercase();
    let Some(mark) = lower.find("must be one of") else {
        return ConstEnum::NotApplicable;
    };
    let segment = &text[mark + "must be one of".len()..];
    let segment = const_enum_segment(segment);
    let strict = segment.contains('*') || segment.contains('+');
    let mut values: Vec<i64> = Vec::new();
    let mut first_bad: Option<String> = None;
    for raw_item in segment
        .split(',')
        .flat_map(|part| part.split(" or "))
        .flat_map(|part| part.split(" and "))
    {
        let item = raw_item.trim();
        let item = item.strip_prefix("or ").unwrap_or(item).trim();
        let item = item.strip_prefix("and ").unwrap_or(item).trim();
        // Trailing parenthetical annotation, e.g. "7322096 (0x6FB9F0)".
        let item = match item.find(" (0x") {
            Some(pos) => item[..pos].trim(),
            None => item,
        };
        if item.is_empty() {
            continue;
        }
        match parse_int_expr(item) {
            Some(v) => values.push(v),
            None => {
                if first_bad.is_none() {
                    // Strip trailing prose words after a numeric item
                    // ("7 for users") is out of scope; the item as
                    // written is the unparsable candidate.
                    first_bad = Some(item.to_string());
                }
            }
        }
    }
    // Mixed valid+invalid items are an invalid numeric enum even
    // without */+ ("must be one of x, or 7"): silently keeping the
    // valid subset would invent a closed list.
    if strict {
        if let Some(bad) = first_bad {
            return ConstEnum::Invalid(bad);
        }
    } else if !values.is_empty() {
        if let Some(bad) = first_bad {
            return ConstEnum::Invalid(bad);
        }
    }
    if values.is_empty() {
        return if strict {
            ConstEnum::Invalid(segment.trim().to_string())
        } else {
            ConstEnum::NotApplicable
        };
    }
    {
        let mut seen = std::collections::BTreeSet::new();
        values.retain(|v| seen.insert(*v));
    }
    if let Some(pos) = lower.find("pass ") {
        let rest = &text[pos + 5..];
        let token: String =
            rest.chars().take_while(|c| c.is_ascii_digit() || *c == '-').collect();
        if let Ok(sentinel) = token.parse::<i64>() {
            if !values.contains(&sentinel) {
                values.push(sentinel);
            }
        }
    }
    ConstEnum::Parsed(values)
}

enum ConstEnum {
    NotApplicable,
    Parsed(Vec<i64>),
    Invalid(String),
}


#[derive(Debug, Clone)]
pub struct SemanticDiagnostic {
    pub kind: &'static str,
    pub field: String,
    pub owner: String,
    pub message: String,
}

#[derive(Clone)]
struct ClauseFacts {
    const_values: Vec<String>,
    enumeration: bool,
    enum_strings: Vec<String>,
    defaults: Vec<String>,
    diagnostics: Vec<SemanticDiagnostic>,
    // resolved in validation below
    const_value: Option<String>,
    default: Option<String>,
}

fn push_distinct(values: &mut Vec<String>, v: String) {
    if !values.contains(&v) {
        values.push(v);
    }
}

type Tok<'a> = (String, bool, bool, bool, bool); // (text, quoted, italic, code/link value, preceded_by_comma)

fn segment_clauses(description: TypeParsingUnit) -> Result<Vec<Vec<Tok<'static>>>> {
    let mut clauses = Vec::new();
    for sentence in description.sentences()? {
        let sentence_ref: &SentenceRef = sentence.as_ref();
        let mut current: Vec<Tok<'static>> = Vec::new();
        for part in sentence_ref.parts() {
            let raw = part.as_inner();
            let text = raw.strip_suffix(';').unwrap_or(raw).to_string();
            let boundary = raw.ends_with(';');
            current.push((text, part.has_quotes(), part.is_italic(), part.is_value_token() && !part.has_quotes() && !part.is_italic(), part.preceded_by_comma()));
            if boundary {
                clauses.push(std::mem::take(&mut current));
            }
        }
        clauses.push(current);
    }
    Ok(clauses)
}

fn negated_before(clause: &[Tok<'_>], upto: usize) -> bool {
    // Negation binds a fact window only through auxiliaries and
    // adverbs: "not always X", "never be one of ...", "need not
    // ever be ...", "isn't one of ...". A "not" inside a preceding
    // condition ("unless x is not specified, defaults to ...")
    // does not negate the fact, and neither does negation after
    // the fact ("defaults to X and never changes") or across "but".
    const AUX: &[&str] = &[
        "be", "always", "ever", "explicitly", "necessarily", "exactly", "only", "also", "to",
        "need", "needs", "needed",
    ];
    let upto = upto.min(clause.len());
    for back in 1..=6usize {
        if upto < back {
            break;
        }
        let tok = clause[upto - back].0.to_ascii_lowercase();
        if tok == "but" {
            return false;
        }
        if tok == "not" || tok == "never" || tok == "cannot" || tok.ends_with("n't") {
            return clause[upto - back + 1..upto]
                .iter()
                .all(|t| AUX.iter().any(|a| t.0.eq_ignore_ascii_case(a)));
        }
        if !AUX.contains(&tok.as_str()) {
            return false;
        }
    }
    false
}

fn is_predicate_word(word: &str) -> bool {
    matches!(
        word.to_ascii_lowercase().as_str(),
        "one" | "a" | "an" | "the" | "it" | "this" | "that" | "specified" | "present"
            | "used" | "sent" | "shown" | "available" | "included" | "supported"
            | "created" | "deleted" | "required" | "allowed" | "enabled" | "disabled"
            | "hidden" | "visible" | "related" | "known" | "unique" | "valid"
            | "appropriate" | "empty" | "active" | "open" | "closed" | "exactly"
            | "least" | "most" | "more" | "less" | "greater" | "smaller" | "larger"
            | "no" | "not" | "provided" | "different" | "set" | "received" | "filled"
            | "equal" | "same" | "based" | "associated" | "considered" | "treated"
            | "taken" | "given" | "done" | "made" | "selected" | "chosen" | "true"
            | "false"
    )
}

fn extract_clause_facts(
    description: TypeParsingUnit,
    field_name: &str,
) -> Result<ClauseFacts> {
    let clauses = segment_clauses(description)?;
    let mut facts = ClauseFacts {
        const_values: Vec::new(),
        enumeration: false,
        enum_strings: Vec::new(),
        defaults: Vec::new(),
        diagnostics: Vec::new(),
        const_value: None,
        default: None,
    };

    for clause in &clauses {
        // Scope: extraction stops where an example or suffix
        // phrase begins, but a real fact after that phrase in the
        // same clause still counts ("must end with \u{201c}bot\u{201d} and
        // must be one of ...", "For example \u{201c}z\u{201d}, the type must
        // be photo"). The example/suffix segment itself (marker
        // plus its value) is excised; surrounding prose context
        // needed by plain-word gates is preserved.
        let cut = clause
            .windows(2)
            .position(|w| {
                (w[0].0.eq_ignore_ascii_case("for") && w[1].0.eq_ignore_ascii_case("example"))
                    || (w[0].0.eq_ignore_ascii_case("end") && w[1].0.eq_ignore_ascii_case("with"))
            })
            .unwrap_or(clause.len());
        let find_trigger = |from: usize| -> Option<usize> {
            let lowered0: Vec<String> =
                clause.iter().map(|t| t.0.to_ascii_lowercase()).collect();
            (from..clause.len()).find(|&i| {
                let w2 = |a: &str, b: &str| {
                    lowered0.get(i).is_some_and(|x| x == a)
                        && lowered0.get(i + 1).is_some_and(|x| x == b)
                };
                w2("must", "be")
                    || w2("one", "of")
                    || w2("can", "be")
                    || w2("choose", "one")
                    || w2("defaults", "to")
                    || w2("by", "default")
                    || lowered0.get(i).is_some_and(|x| x == "always")
                    || lowered0.get(i).is_some_and(|x| x == "either")
            })
        };
        let clause_owned: Vec<Tok<'_>> = if cut == 0 {
            match find_trigger(0) {
                Some(pos) if pos > 0 => {
                    let mut start = pos.saturating_sub(4);
                    while start < pos {
                        let t = &clause[start];
                        let low = t.0.to_ascii_lowercase();
                        if t.1 || t.2 || t.3 || low == "for" || low == "example" {
                            start += 1;
                        } else {
                            break;
                        }
                    }
                    clause[start..].to_vec()
                }
                _ => Vec::new(),
            }
        } else if cut < clause.len() {
            match find_trigger(cut + 2) {
                Some(pos) => {
                    let mut v: Vec<Tok<'_>> = clause[..cut].to_vec();
                    v.extend(clause[pos..].iter().cloned());
                    v
                }
                None => clause[..cut].to_vec(),
            }
        } else {
            clause.clone()
        };
        let clause: &[Tok<'_>] = &clause_owned;
        if clause.is_empty() {
            continue;
        }
        let lowered: Vec<String> = clause.iter().map(|t| t.0.to_ascii_lowercase()).collect();
        // Negation binds per fact window (negated_before): a negated
        // first fact must not suppress a later, unnegated one.
        let has_window = |a: &str, b: &str| lowered.windows(2).any(|w| w[0] == a && w[1] == b);

        // --- Const / enumeration marker (discriminator forms) ---
        let mut clause_enumeration = false;
        'const_scan: for (i, w) in clause.windows(2).enumerate() {
            if w[0].0.eq_ignore_ascii_case("always")
                && (w[1].1 || w[1].2 || w[1].3)
                && !negated_before(clause, i)
            {
                if clause.get(i + 2).is_some_and(|n: &Tok<'_>| n.0 == "or") {
                    clause_enumeration = true;
                    break 'const_scan;
                }
                push_distinct(&mut facts.const_values, w[1].0.clone());
            }
        }
        if !clause_enumeration {
            for (i, w) in clause.windows(3).enumerate() {
                if w[0].0.eq_ignore_ascii_case("must")
                    && w[1].0.eq_ignore_ascii_case("be")
                    && !negated_before(clause, i)
                {
                    let x = &w[2];
                    if clause.get(i + 3).is_some_and(|n: &Tok<'_>| n.0 == "or") {
                        clause_enumeration = true;
                        break;
                    }
                    let is_last = i + 3 == clause.len();
                    let plain_word = !is_predicate_word(&x.0)
                        // Prepositions block only mid-phrase
                        // ("must be at most ...", "must be of the
                        // size ..."); clause-final "must be in" is a
                        // literal discriminator value.
                        && !(matches!(
                            x.0.to_ascii_lowercase().as_str(),
                            "of" | "at" | "up" | "to" | "in" | "on" | "for" | "within"
                                | "under" | "over" | "between"
                        ) && !is_last)
                        && (is_last
                            || clause[..i].iter().any(|t| {
                                t.0.eq_ignore_ascii_case(field_name)
                                    || t.0.eq_ignore_ascii_case("type")
                                    || t.0.eq_ignore_ascii_case("source")
                            }));
                    if x.1 || x.2 || x.3 || plain_word {
                        push_distinct(&mut facts.const_values, x.0.clone());
                    }
                }
            }
        }

        // Plain-word always forms: "Type must always be auto",
        // "Type is always auto" (value is a plain word, context is
        // a type/source/field subject or the clause-final value).
        if !clause_enumeration {
            let plain_ctx = |upto: usize| {
                clause[..upto].iter().any(|t| {
                    t.0.eq_ignore_ascii_case(field_name)
                        || t.0.eq_ignore_ascii_case("type")
                        || t.0.eq_ignore_ascii_case("source")
                })
            };
            for (i, w) in clause.windows(4).enumerate() {
                if w[0].0.eq_ignore_ascii_case("must")
                    && w[1].0.eq_ignore_ascii_case("always")
                    && w[2].0.eq_ignore_ascii_case("be")
                    && !negated_before(clause, i)
                {
                    let x = &w[3];
                    let is_last = i + 4 == clause.len();
                    if (!x.1 && !x.2 && !x.3
                        && !is_predicate_word(&x.0)
                        && (is_last || plain_ctx(i)))
                        || x.1
                        || x.2
                        || x.3
                    {
                        push_distinct(&mut facts.const_values, x.0.clone());
                    }
                }
            }
            for (i, w) in clause.windows(2).enumerate() {
                if w[0].0.eq_ignore_ascii_case("always") && !negated_before(clause, i) {
                    let x = &w[1];
                    let is_last = i + 2 == clause.len();
                    if !x.1
                        && !x.2
                        && !x.3
                        && !x.0.eq_ignore_ascii_case("be")
                        && !is_predicate_word(&x.0)
                        && (is_last || plain_ctx(i))
                    {
                        push_distinct(&mut facts.const_values, x.0.clone());
                    }
                }
            }
        }

        // --- Enumeration items ---
        let is_val = |t: &Tok<'_>| t.1 || t.2 || t.3;
        let quoted_or_adjacent = clause
            .windows(3)
            .any(|w| is_val(&w[0]) && w[1].0 == "or" && is_val(&w[2]));
        // "can be <items>" counts only when the listing starts
        // immediately after can-be; "can be ignored/available only
        // for \u{201c}x\u{201d}" prose must not become an enumeration.
        let can_be_items = lowered.windows(2).enumerate().any(|(i, w)| {
            w[0] == "can" && w[1] == "be" && clause.get(i + 2).is_some_and(is_val)
        });
        // Trigger candidates: (window_start_for_negation, harvest_start).
        // "one of" needs a value (or "the following") right after;
        // "either" needs a value (optionally article-led) right
        // after -- prose uses ("either way", "one of the \u{201c}core\u{201d}
        // values") are not enumerations.
        let mut candidates: Vec<(usize, usize)> = Vec::new();
        for (i, w) in lowered.windows(2).enumerate() {
            if w[0] == "one" && w[1] == "of" {
                let after = clause.get(i + 2);
                if after.is_some_and(is_val) {
                    candidates.push((i, i + 2));
                } else if after.is_some_and(|t| t.0.eq_ignore_ascii_case("the"))
                    && clause.get(i + 3).is_some_and(|t| t.0.eq_ignore_ascii_case("following"))
                {
                    candidates.push((i, i + 4));
                } else if after.is_some_and(|t| !t.1 && !t.2 && !t.3)
                    && lowered[i + 2..].iter().any(|t| t == "or" || t == "and")
                {
                    // Unquoted list: "one of a, b, or c".
                    candidates.push((i, i + 2));
                }
            }
            if w[0] == "choose" && w[1] == "one" {
                let start = if clause.get(i + 2).is_some_and(|t| t.0.eq_ignore_ascii_case("of")) {
                    i + 3
                } else {
                    i + 2
                };
                candidates.push((i, start));
            }
            if w[0] == "can" && w[1] == "be" && clause.get(i + 2).is_some_and(is_val) {
                candidates.push((i, i + 2));
            }
            if w[0] == "can" && w[1] == "be"
                && clause.get(i + 2).is_some_and(|t| t.0.eq_ignore_ascii_case("either"))
                && clause.get(i + 3).is_some_and(is_val)
            {
                candidates.push((i, i + 3));
            }
            if w[0] == "can"
                && w[1] == "be"
                && clause.get(i + 2).is_some_and(|t| !t.1 && !t.2 && !t.3)
                && lowered[i + 2..].iter().any(|t| t == "or" || t == "and")
                && !lowered[i + 2..].iter().any(|t| {
                    matches!(
                        t.as_str(),
                        "for" | "when" | "if" | "unless" | "is" | "are" | "the"
                            | "to" | "of" | "by" | "with" | "from" | "used" | "use"
                    )
                })
            {
                // Unquoted numeric list: "can be 1, 2, or 3".
                // Skip a following "either" so it is not harvested
                // as a plain list item.
                let start = if clause
                    .get(i + 2)
                    .is_some_and(|t| t.0.eq_ignore_ascii_case("either"))
                {
                    i + 3
                } else {
                    i + 2
                };
                candidates.push((i, start));
            }
            if w[0] == "can" && w[1] == "be"
                && clause.get(i + 2).is_some_and(|t| t.0.eq_ignore_ascii_case("either"))
                && clause.get(i + 3).is_some_and(|t| !t.1 && !t.2 && !t.3)
                && lowered[i + 3..].iter().any(|t| t == "or" || t == "and")
            {
                // "can be either auto or manual" (plain words).
                candidates.push((i, i + 3));
            }
            if (w[0] == "pass" || w[0] == "including")
                && clause.get(i + 1).is_some_and(is_val)
                && clause
                    .windows(3)
                    .enumerate()
                    .any(|(j, ww)| {
                        j >= i + 1
                            && is_val(&ww[0])
                            && ww[1].0 == "or"
                            && is_val(&ww[2])
                    })
            {
                // "pass \u{201c}regular\u{201d}, ..." list introducer with a
                // real or-list; bare "pass \u{201c}attach://...\u{201d} to
                // upload" instructions are not enumerations.
                candidates.push((i, i + 1));
            }
            if w[0] == "always" && clause.get(i + 1).is_some_and(is_val)
                && clause.get(i + 2).is_some_and(|t| t.0 == "or")
            {
                candidates.push((i, i + 1));
            }
        }
        if let Some(pos) = lowered.iter().position(|t| t == "either") {
            let a = clause.get(pos + 1);
            let b = clause.get(pos + 2);
            let article = a.is_some_and(|t| {
                t.0.eq_ignore_ascii_case("a") || t.0.eq_ignore_ascii_case("an")
            });
            if a.is_some_and(is_val) || (article && b.is_some_and(is_val)) {
                candidates.push((pos, pos + 1));
            }
        }
        if quoted_or_adjacent {
            // Standalone value-or-value window ("Poll type,
            // \u{201c}quiz\u{201d} or \u{201d}regular\u{201d}, defaults to ...") is an
            // enumeration unless a verb follows the list, which
            // makes it a prose mention ("\u{201c}a\u{201d} or \u{201c}b\u{201d} are
            // examples", "... is mentioned"). Code/link-only
            // windows need a quoted/italic member.
            if let Some(pos) = clause.windows(3).position(|w| {
                is_val(&w[0])
                    && w[1].0 == "or"
                    && is_val(&w[2])
                    && (w[0].1 || w[0].2 || w[2].1 || w[2].2)
            }) {
                let followed_by_verb = clause.get(pos + 3).is_some_and(|t| {
                    matches!(
                        t.0.to_ascii_lowercase().as_str(),
                        "are" | "is" | "was" | "were" | "be" | "been"
                    )
                });
                if !followed_by_verb {
                    let win = if pos >= 2
                        && clause[pos - 2].0.eq_ignore_ascii_case("one")
                        && clause[pos - 1].0.eq_ignore_ascii_case("of")
                    {
                        pos - 2
                    } else {
                        pos
                    };
                    candidates.push((win, pos));
                }
            }
        }
        if clause_enumeration && candidates.is_empty() {
            candidates.push((0, 0));
        }
        let _ = (can_be_items, has_window("one", "of"));
        candidates.sort();
        // Earliest unnegated trigger wins; a negated trigger (\u{201c}need
        // not be one of ...\u{201d}) harvests nothing, but an unnegated
        // one after \u{201c}but\u{201d} still counts.
        if let Some(&(_, harvest_start)) = candidates
            .iter()
            .find(|&&(win, _)| !negated_before(clause, win))
        {
            let enum_before = facts.enum_strings.len();
            // Limited backtrack: a quoted-or window may not be the
            // list head ("pass \u{201c}regular\u{201d}, \u{201c}mask\u{201d}, or ...").
            // Include the preceding value run only when it starts
            // the clause or follows a list introducer; a prose
            // mention before a finite verb ("Uses \u{201c}dashboard\u{201d}
            // \u{201c}a\u{201d} or \u{201c}b\u{201d}") stays excluded.
            let harvest_start = {
                let mut run = harvest_start;
                while run > 0 && is_val(&clause[run - 1]) && !clause[run - 1].0.is_empty() {
                    run -= 1;
                }
                if run == harvest_start {
                    harvest_start
                } else if run == 0 {
                    run
                } else {
                    let before = clause[run - 1].0.to_ascii_lowercase();
                    const INTRODUCERS: &[&str] = &[
                        "pass", "be", "either", "choose", "including", "following", "can",
                        "must", "always", "one", "of", "or",
                    ];
                    if INTRODUCERS.contains(&before.as_str()) {
                        run
                    } else {
                        harvest_start
                    }
                }
            };
            // Harvest boundary: contrast/explanation markers and
            // a following "for X or Y" alternative list end this
            // enumeration ("must be one of a or b, but need not be
            // one of c or d", "..., namely x or y", "... for
            // \u{201c}premium\u{201d} or \u{201c}free\u{201d} users").
            let mut harvest_end = clause.len();
            {
                let mut seen_any = false;
                for idx in harvest_start..clause.len() {
                    let tok = &clause[idx];
                    if is_val(tok) {
                        seen_any = true;
                    }
                    if seen_any {
                        let low = tok.0.to_ascii_lowercase();
                        if low == "but" || low == "namely" {
                            harvest_end = idx;
                            break;
                        }
                        if low == "for"
                            && clause.get(idx + 1).is_some_and(is_val)
                            && clause.get(idx + 2).is_some_and(|t| t.0 == "or")
                            && clause.get(idx + 3).is_some_and(is_val)
                        {
                            harvest_end = idx;
                            break;
                        }
                    }
                }
            }
            // Bare-list tail shape decides plain-word harvest and
            // also admits code/link items in list position.
            let tail = clause.get(harvest_start..harvest_end).unwrap_or(&[]);
            const STOP: &[&str] = &[
                "for", "when", "if", "unless", "is", "are", "was", "were", "be",
                "been", "to", "of", "by", "with", "from", "on", "in", "at", "per", "used",
                "using", "use", "can", "must", "should", "will", "would", "may", "might", "the",
                "either",
            ];
            let bare_list = tail.iter().any(|t| t.0 == "or" || t.0 == "and")
                && tail.iter().all(|t| {
                    is_val(t)
                        || t.0 == "or"
                        || t.0 == "and"
                        || !STOP.iter().any(|w| t.0.eq_ignore_ascii_case(w))
                });
            let mut seen_value = false;
            for (idx, tok) in clause.iter().enumerate().skip(harvest_start).take_while(|(i, _)| *i < harvest_end) {
                if !is_val(tok) || tok.0.is_empty() || (tok.3 && tok.0.starts_with('.')) {
                    continue;
                }
                // Code/link tokens count in list position only:
                // first value, after "or", after another value, or
                // in a bare list. Prose links after function words
                // ("typing for <a>text messages</a>") stay out.
                let list_position = !seen_value
                    || bare_list
                    || clause.get(idx.wrapping_sub(1)).is_some_and(|prev| {
                        prev.0 == "or" || is_val(prev)
                    });
                if !tok.3 || list_position {
                    push_distinct(&mut facts.enum_strings, tok.0.clone());
                }
                seen_value = true;
            }
            if facts.enum_strings.len() > enum_before {
                facts.enumeration = true;
            }
            if bare_list {
                if tail.iter().any(|t| t.4) {
                    // Comma-aware grouping: multiword plain values
                    // ("high quality, low quality, or standard")
                    // are single items split at comma boundaries.
                    let mut group: Vec<String> = Vec::new();
                    for (j, tok) in tail.iter().enumerate() {
                        if is_val(tok) || tok.0 == "or" || tok.0 == "and" {
                            if !group.is_empty() {
                                push_distinct(
                                    &mut facts.enum_strings,
                                    group.join(" "),
                                );
                                group.clear();
                            }
                            continue;
                        }
                        if tok.0.is_empty() {
                            continue;
                        }
                        if j == 0
                            && matches!(tok.0.as_str(), "a" | "an" | "the")
                            && tail.get(1).is_some_and(is_val)
                        {
                            continue;
                        }
                        if tok.4 && !group.is_empty() {
                            push_distinct(&mut facts.enum_strings, group.join(" "));
                            group.clear();
                        }
                        group.push(tok.0.clone());
                    }
                    if !group.is_empty() {
                        push_distinct(&mut facts.enum_strings, group.join(" "));
                    }
                } else {
                    for (j, tok) in tail.iter().enumerate() {
                        // Skip a leading article ("either a ...").
                        if j == 0
                            && matches!(tok.0.as_str(), "a" | "an" | "the")
                            && !is_val(tok)
                            && tail.get(1).is_some_and(is_val)
                        {
                            continue;
                        }
                        if !is_val(tok) && tok.0 != "or" && tok.0 != "and" && !tok.0.is_empty() {
                            push_distinct(&mut facts.enum_strings, tok.0.clone());
                        }
                    }
                }
                if facts.enum_strings.len() > enum_before {
                    facts.enumeration = true;
                }
            }
        }

        // --- Default (conditional defaults stay unresolved) ---
        {
            // "...which is 30 by default" / "is 100 by default".
            for w in clause.windows(4) {
                if w[0].0.eq_ignore_ascii_case("is")
                    && w[2].0.eq_ignore_ascii_case("by")
                    && w[3].0.eq_ignore_ascii_case("default")
                    && !w[1].1
                    && !w[1].2
                    && !w[1].3
                {
                    if w[1].0.parse::<i64>().is_ok() {
                        push_distinct(&mut facts.defaults, w[1].0.clone());
                    }
                }
            }
            let mut conditional_direction: Option<String> = None;
            for (i, w) in clause.windows(2).enumerate() {
                let is_defaults_to = w[0].0.eq_ignore_ascii_case("defaults")
                    && w[1].0.eq_ignore_ascii_case("to");
                let is_by_default =
                    w[0].0.eq_ignore_ascii_case("by") && w[1].0.eq_ignore_ascii_case("default");
                if !(is_defaults_to || is_by_default) {
                    continue;
                }
                if negated_before(clause, i) {
                    continue;
                }
                let article_skipped_from = i + 2;
                let mut j = i + 2;
                while j < clause.len()
                    && matches!(clause[j].0.as_str(), "a" | "an" | "the")
                    && !clause[j].1
                    && !clause[j].2
                    && !clause[j].3
                {
                    j += 1;
                }
                let article_skipped = j > article_skipped_from;
                // Copula forms (subject up to two words after the
                // article): "the mode is auto", "the current mode is
                // auto", "the mode is set to auto", "the mode is a
                // regular one". A passive verb after the copula
                // ("a um mode is used") is not a value; a negated
                // copula ("is not auto") yields no default.
                const COPULA_VERBS: &[&str] = &[
                    "used", "set", "shown", "created", "given", "taken", "provided",
                    "sent", "stored", "saved", "applied", "selected", "treated",
                    "done", "made", "supported", "available",
                ];
                let mut value_idx = j;
                let mut copula_found = false;
                let mut negated_copula = false;
                for k in j..(j + 3).min(clause.len()) {
                    if !(clause[k].0.eq_ignore_ascii_case("is")
                        || clause[k].0.eq_ignore_ascii_case("are"))
                    {
                        continue;
                    }
                    let after = clause.get(k + 1);
                    match after {
                        Some(t)
                            if t.0.eq_ignore_ascii_case("not")
                                || t.0.eq_ignore_ascii_case("never") =>
                        {
                            negated_copula = true;
                        }
                        Some(t)
                            if COPULA_VERBS
                                .iter()
                                .any(|v| t.0.eq_ignore_ascii_case(v)) =>
                        {
                            // "is set to auto": value after "to".
                            if clause.get(k + 2).is_some_and(|x| x.0.eq_ignore_ascii_case("to"))
                                && clause.get(k + 3).is_some()
                            {
                                value_idx = k + 3;
                                copula_found = true;
                            }
                        }
                        Some(_) => {
                            value_idx = k + 1;
                            // Adverbs after the copula are not the
                            // value: "the mode is currently auto".
                            const COPULA_ADVERBS: &[&str] = &[
                                "currently", "generally", "typically", "usually", "normally",
                                "always", "already", "still",
                            ];
                            while clause.get(value_idx).is_some_and(|t| {
                                COPULA_ADVERBS
                                    .iter()
                                    .any(|a| t.0.eq_ignore_ascii_case(a))
                            }) && clause.get(value_idx + 1).is_some()
                            {
                                value_idx += 1;
                            }
                            // Article after copula: "is a regular one".
                            if clause
                                .get(value_idx)
                                .is_some_and(|t| {
                                    matches!(t.0.as_str(), "a" | "an" | "the")
                                        && !t.1
                                        && !t.2
                                        && !t.3
                                })
                                && clause.get(value_idx + 1).is_some()
                            {
                                value_idx += 1;
                            }
                            copula_found = true;
                        }
                        None => {}
                    }
                    break;
                }
                if negated_copula {
                    continue;
                }
                // By-default plain fallback requires an article
                // ("a regular sticker set ...", "a um mode ...") or
                // a copula value; a bare subject noun ("all photos
                // are shown") is not a default value.
                if is_by_default
                    && !copula_found
                    && !article_skipped
                    && clause
                        .get(value_idx)
                        .is_some_and(|t| !t.1 && !t.2 && !t.3)
                {
                    continue;
                }
                // Multiword plain values: "defaults to high quality".
                // Value/formatting tokens are single parts already;
                // plain alphabetic sequences extend until a function
                // word bounds the phrase.
                let mut value_end = value_idx + 1;
                // Multiword extension is a defaults-to form only:
                // in by-default copula/subject templates ("a regular
                // sticker set is created") the first plain token is
                // the whole value.
                if is_defaults_to
                    && clause
                        .get(value_idx)
                        .is_some_and(|t| !t.1 && !t.2 && !t.3 && t.0.chars().all(|c| c.is_alphabetic()))
                {
                    const BOUND: &[&str] = &[
                        "for", "when", "if", "unless", "and", "or", "is", "are", "to", "of",
                        "on", "in", "at", "by", "with", "from", "per", "be", "was", "were",
                    ];
                    while clause.get(value_end).is_some_and(|t| {
                        !t.1
                            && !t.2
                            && !t.3
                            && t.0.chars().all(|c| c.is_alphabetic())
                            && !BOUND.iter().any(|b| t.0.eq_ignore_ascii_case(b))
                    }) {
                        value_end += 1;
                    }
                }
                // Thousands grouping with lost commas:
                // "defaults to 1 000 items" tokens are "1","000".
                if clause.get(value_idx).is_some_and(|t| {
                    let digits = t.0.strip_prefix('-').unwrap_or(&t.0);
                    !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
                }) {
                    while clause.get(value_end).is_some_and(|t| {
                        !t.1
                            && !t.2
                            && !t.3
                            && t.0.len() == 3
                            && t.0.chars().all(|c| c.is_ascii_digit())
                    }) {
                        value_end += 1;
                    }
                }
                let value: Option<String> = clause
                    .get(value_idx..value_end)
                    .filter(|slice| !slice.is_empty())
                    .map(|slice| {
                        let numeric_group = slice.iter().enumerate().all(|(k, t)| {
                            let digits = if k == 0 {
                                t.0.strip_prefix('-').unwrap_or(&t.0)
                            } else {
                                &t.0
                            };
                            !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
                        }) && slice.len() > 1;
                        if numeric_group {
                            slice.iter().map(|t| t.0.clone()).collect::<Vec<_>>().join("")
                        } else {
                            slice.iter().map(|t| t.0.clone()).collect::<Vec<_>>().join(" ")
                        }
                    });
                // Conditionality binds to this clause: a leading
                // If/Unless/When, or a trailing when/if/unless phrase,
                // or an immediately following "for" phrase after the
                // value ("defaults to True for promotions of channel
                // administrators"). An "if" explaining the value
                // mid-clause ("True, if the poll needs\u{2026}, defaults to
                // True") is not a condition.
                let starts_conditional = clause.first().is_some_and(|t| {
                    t.0.eq_ignore_ascii_case("if")
                        || t.0.eq_ignore_ascii_case("unless")
                        || t.0.eq_ignore_ascii_case("when")
                });
                let rest = clause.get(value_end..).unwrap_or(&[]);
                let trailing_word = rest.iter().find(|t| {
                    t.0.eq_ignore_ascii_case("when")
                        || t.0.eq_ignore_ascii_case("if")
                        || t.0.eq_ignore_ascii_case("unless")
                        || t.0.eq_ignore_ascii_case("for")
                });
                let trailing_conditional = rest
                    .first()
                    .is_some_and(|t| t.0.eq_ignore_ascii_case("for"))
                    || rest.iter().any(|t| {
                        t.0.eq_ignore_ascii_case("when")
                            || t.0.eq_ignore_ascii_case("if")
                            || t.0.eq_ignore_ascii_case("unless")
                    });
                if starts_conditional || trailing_conditional {
                    if conditional_direction.is_none() {
                        let direction = if starts_conditional {
                            clause[0].0.to_ascii_lowercase()
                        } else if let Some(t) = trailing_word {
                            t.0.to_ascii_lowercase()
                        } else {
                            "conditional".to_string()
                        };
                        conditional_direction = Some(direction);
                    }
                    continue;
                }
                if let Some(v) = value {
                    if !v.is_empty() {
                        push_distinct(&mut facts.defaults, v);
                    }
                }
            }
            if let Some(direction) = conditional_direction {
                facts.diagnostics.push(SemanticDiagnostic {
                    kind: "unresolved-conditional",
                    field: String::new(),
                    owner: String::new(),
                    message: format!(
                        "conditional default ({direction}) kept as prose, not a structured default"
                    ),
                });
            }
        }
    }

    // --- Cross-clause validation (I3) ---
    facts.const_value = match facts.const_values.len() {
        0 => None,
        1 => Some(facts.const_values[0].clone()),
        _ => {
            facts.diagnostics.push(SemanticDiagnostic {
                kind: "conflicting-const",
                field: String::new(),
                owner: String::new(),
                message: format!(
                    "conflicting const candidates {:?}; keeping none",
                    facts.const_values
                ),
            });
            None
        }
    };
    facts.default = match facts.defaults.len() {
        0 => None,
        1 => Some(facts.defaults[0].clone()),
        _ => {
            facts.diagnostics.push(SemanticDiagnostic {
                kind: "conflicting-default",
                field: String::new(),
                owner: String::new(),
                message: format!(
                    "conflicting default candidates {:?}; keeping none",
                    facts.defaults
                ),
            });
            None
        }
    };
    if let Some(c) = &facts.const_value {
        if facts.enum_strings.len() > 1 {
            facts.diagnostics.push(SemanticDiagnostic {
                kind: "const-enum-conflict",
                field: String::new(),
                owner: String::new(),
                message: format!(
                    "const {c:?} conflicts with multi-value enumeration {:?}; keeping enumeration",
                    facts.enum_strings
                ),
            });
            facts.const_value = None;
        } else if facts.enum_strings.len() == 1 && facts.enum_strings[0] != *c {
            facts.diagnostics.push(SemanticDiagnostic {
                kind: "const-enum-conflict",
                field: String::new(),
                owner: String::new(),
                message: format!(
                    "const {c:?} conflicts with single enumeration value {:?}",
                    facts.enum_strings
                ),
            });
            facts.const_value = None;
        }
    }
    if let Some(d) = &facts.default {
        if facts.const_value.is_some() && facts.const_value.as_deref() != Some(d.as_str()) {
            facts.diagnostics.push(SemanticDiagnostic {
                kind: "const-enum-conflict",
                field: String::new(),
                owner: String::new(),
                message: format!(
                    "const {:?} conflicts with default {d:?}; keeping const",
                    facts.const_value
                ),
            });
            facts.default = None;
        } else if facts.const_value.is_some() {
            facts.default = None;
        } else if !facts.enum_strings.is_empty() && !facts.enum_strings.contains(d) {
            facts.diagnostics.push(SemanticDiagnostic {
                kind: "default-outside-enum",
                field: String::new(),
                owner: String::new(),
                message: format!(
                    "default {d:?} is outside enumeration {:?}",
                    facts.enum_strings
                ),
            });
            facts.default = None;
        }
    }

    Ok(facts)
}




/// Combine a bool type's const/default slots with prose facts
/// extracted from the description. A `True`-cell const is never
/// overwritten by prose: a conflicting prose default or prose
/// const is diagnosed (`conflicting-const`) and dropped keeping
/// the const; an agreeing prose fact is redundant and dropped
/// keeping the const. A prose const (`always "false"` clauses,
/// carried in `facts.const_value`) on a plain `Boolean` cell is
/// *not* promoted to the const slot: clause-level extraction
/// cannot distinguish unconditional prose consts from conditional
/// ones ("Always True for supergroups", "Always False, unless
/// ..."), so promoting it would invent unconditional literals.
/// It is diagnosed (`facts-on-unsupported-type`) and kept as
/// prose instead of vanishing silently.
fn bool_with_prose_default(
    const_value: Option<bool>,
    default: Option<bool>,
    parsed: Option<bool>,
    prose_const: Option<&str>,
    diagnostics: &mut Vec<SemanticDiagnostic>,
) -> Type {
    let prose_const_bool =
        prose_const.and_then(|s| s.to_lowercase().parse::<bool>().ok());
    if prose_const.is_some() && prose_const_bool.is_none() && const_value.is_none() {
        diagnostics.push(SemanticDiagnostic {
            kind: "facts-on-unsupported-type",
            field: String::new(),
            owner: String::new(),
            message: format!(
                "prose const {prose_const:?} is not a bool literal; kept as prose"
            ),
        });
    }
    let effective_const = match (const_value, prose_const_bool) {
        (Some(c), Some(p)) if p != c => {
            diagnostics.push(SemanticDiagnostic {
                kind: "conflicting-const",
                field: String::new(),
                owner: String::new(),
                message: format!(
                    "bool const {c} conflicts with prose const {p}; keeping const"
                ),
            });
            Some(c)
        }
        (Some(c), _) => Some(c),
        (None, Some(p)) => {
            diagnostics.push(SemanticDiagnostic {
                kind: "facts-on-unsupported-type",
                field: String::new(),
                owner: String::new(),
                message: format!(
                    "prose const {p} on bool type is not carried as a structured const; kept as prose"
                ),
            });
            None
        }
        (None, None) => None,
    };
    match (effective_const, parsed) {
        (Some(c), Some(p)) if p != c => {
            diagnostics.push(SemanticDiagnostic {
                kind: "conflicting-const",
                field: String::new(),
                owner: String::new(),
                message: format!(
                    "bool const {c} conflicts with prose default {p}; keeping const"
                ),
            });
            Type::Bool { const_value: Some(c), default: None }
        }
        (Some(c), _) => Type::Bool { const_value: Some(c), default: None },
        (None, Some(p)) => Type::Bool { const_value: None, default: Some(p) },
        (None, None) => Type::Bool { const_value: None, default },
    }
}

fn apply_facts_to_type(
    ty: Type,
    facts: &ClauseFacts,
    min: &Option<String>,
    max: &Option<String>,
    plain_description: &str,
    diagnostics: &mut Vec<SemanticDiagnostic>,
    suppress_numeric_enum: bool,
) -> (Type, bool) {
    let has_facts = facts.const_value.is_some()
        || facts.default.is_some()
        || !facts.enum_strings.is_empty()
        || min.is_some()
        || max.is_some();
    match ty {
        Type::String {
            default,
            min_len,
            max_len,
            one_of,
            const_value,
        } => {
            if !has_facts {
                return (Type::String { default, min_len, max_len, one_of, const_value }, false);
            }
            let min_len2 = min.as_deref().and_then(|v| v.parse().ok()).or(min_len);
            let max_len2 = max.as_deref().and_then(|v| v.parse().ok()).or(max_len);
            if let Some(c) = &facts.const_value {
                return (
                    Type::String {
                        default: None,
                        min_len: min_len2,
                        max_len: max_len2,
                        one_of: vec![c.clone()],
                        const_value: Some(c.clone()),
                    },
                    true,
                );
            }
            (
                Type::String {
                    default: facts.default.clone().or(default),
                    min_len: min_len2,
                    max_len: max_len2,
                    one_of: if facts.enumeration
                        && !facts.enum_strings.is_empty()
                        && !(suppress_numeric_enum
                            && facts
                                .enum_strings
                                .iter()
                                .all(|x| x.parse::<i64>().is_ok()))
                    {
                        facts.enum_strings.clone()
                    } else {
                        one_of
                    },
                    const_value,
                },
                true,
            )
        }
        Type::Integer {
            default,
            min: tmin,
            max: tmax,
            one_of,
        } => {
            let parsed: Vec<i64> = match const_enum(plain_description) {
                ConstEnum::Parsed(v) => v,
                ConstEnum::NotApplicable => facts
                    .enum_strings
                    .iter()
                    .filter_map(|x| x.parse().ok())
                    .collect(),
                ConstEnum::Invalid(item) => {
                    let message = format!(
                        "unparsable numeric enum item {item:?}; kept unresolved"
                    );
                    if !diagnostics.iter().any(|d| {
                        d.kind == "invalid-numeric-enum" && d.message == message
                    }) {
                        diagnostics.push(SemanticDiagnostic {
                            kind: "invalid-numeric-enum",
                            field: String::new(),
                            owner: String::new(),
                            message,
                        });
                    }
                    vec![]
                }
            };
            let consumed = has_facts
                || !parsed.is_empty();
            (
                Type::Integer {
                    default: facts
                        .default
                        .as_deref()
                        .and_then(|d| d.parse().ok())
                        .or(default),
                    min: min.as_deref().and_then(|v| v.parse().ok()).or(tmin),
                    max: max.as_deref().and_then(|v| v.parse().ok()).or(tmax),
                    one_of: if parsed.is_empty() { one_of } else { parsed },
                },
                consumed,
            )
        }
        Type::Bool { const_value, default } => {
            let parsed = facts
                .default
                .as_deref()
                .and_then(|d| d.to_lowercase().parse().ok());
            let prose_const_bool = facts
                .const_value
                .as_deref()
                .and_then(|s| s.to_lowercase().parse::<bool>().ok());
            (
                bool_with_prose_default(
                    const_value,
                    default,
                    parsed,
                    facts.const_value.as_deref(),
                    diagnostics,
                ),
                (parsed.is_some() || prose_const_bool.is_some())
                    && min.is_none()
                    && max.is_none()
                    && (facts.const_value.is_none() || prose_const_bool.is_some())
                    && facts.enum_strings.is_empty(),
            )
        }
        Type::Or(types) => {
            let has_integer = types.iter().any(|t| matches!(t, Type::Integer { .. }));
            let has_bool = types.iter().any(|t| matches!(t, Type::Bool { .. }));
            let mut consumed_any = false;
            let out = types
                .into_iter()
                .map(|branch| {
                    let suppress =
                        has_integer && matches!(branch, Type::String { .. });
                    // A bool-shaped default ("true"/"false") belongs to
                    // the Bool branch; sharing the same ClauseFacts with
                    // a String sibling would invent a string default
                    // "true" that the docs never stated.
                    let mut cloned_facts;
                    let branch_facts = if has_bool
                        && matches!(branch, Type::String { .. })
                        && facts
                            .default
                            .as_deref()
                            .is_some_and(|d| matches!(d.to_lowercase().as_str(), "true" | "false"))
                    {
                        cloned_facts = facts.clone();
                        cloned_facts.default = None;
                        &cloned_facts
                    } else {
                        facts
                    };
                    let (ty, consumed) = apply_facts_to_type(
                        branch,
                        branch_facts,
                        min,
                        max,
                        plain_description,
                        diagnostics,
                        suppress,
                    );
                    consumed_any |= consumed;
                    ty
                })
                .collect();
            (Type::Or(out), consumed_any)
        }
        Type::Array(inner) => {
            // Element bounds carry to the inner type ("Array of
            // Integer: Values between 1-100"); element const/default/
            // enum facts do not describe the array itself.
            let inner_facts = ClauseFacts {
                const_values: vec![],
                enumeration: false,
                enum_strings: vec![],
                defaults: vec![],
                diagnostics: vec![],
                const_value: None,
                default: None,
            };
            let (ty, consumed) = apply_facts_to_type(
                *inner,
                &inner_facts,
                min,
                max,
                plain_description,
                diagnostics,
                false,
            );
            (Type::Array(Box::new(ty)), consumed)
        }
        other => (other, false),
    }
}



/// Fallback numeric-range extraction from description prose for
/// forms the MinMax sentence patterns do not anchor on:
/// "between A and B", "from A to B", "at least A and no more
/// than B", standalone "A-B" range tokens, arithmetic range
/// ends ("0 - 7 * 24 * 60"), and "(up to N characters)".
/// Returns a range only when exactly one distinct candidate
/// exists in the whole description (ambiguity -> None).
fn fallback_range(plain: &str) -> (Option<String>, Option<String>) {
    fn toks(plain: &str) -> Vec<String> {
        plain
            .split_whitespace()
            .map(|t| t.trim_matches(|c| matches!(c, '.' | ';' | ',' | '(' | ')')).to_string())
            .filter(|t| !t.is_empty())
            .collect()
    }
    fn as_int_token(t: &str) -> Option<i64> {
        t.parse::<i64>().ok()
    }
    let lower = plain.to_ascii_lowercase();
    let words = toks(&lower);
    let mut candidates: Vec<(Option<i64>, Option<i64>)> = Vec::new();
    let mut push = |c: (Option<i64>, Option<i64>)| {
        if !candidates.contains(&c) {
            candidates.push(c);
        }
    };
    // between A and B / from A to B (byte units are not character
    // lengths; conditional hex alternatives are not single ranges)
    let conditional_hex = lower.contains(" or 0x");
    for (wi, w) in words.windows(4).enumerate() {
        let bytes_after = words.get(wi + 4).is_some_and(|x| x == "bytes");
        if bytes_after {
            continue;
        }
        if w[0] == "between" && !conditional_hex {
            if let (Some(a), Some(b)) = (as_int_token(&w[1]), as_int_token(&w[3])) {
                if w[2] == "and" && a <= b {
                    push((Some(a), Some(b)));
                }
            }
        }
        if w[0] == "from" && w[2] == "to" {
            if let (Some(a), Some(b)) = (as_int_token(&w[1]), as_int_token(&w[3])) {
                if a <= b {
                    push((Some(a), Some(b)));
                }
            }
        }
    }
    // at least A and no more than B
    if let Some(pos) = lower.find("at least ") {
        let rest = &lower[pos + "at least ".len()..];
        let a_tok: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '-').collect();
        if let Ok(a) = a_tok.parse::<i64>() {
            if let Some(p2) = rest.find("no more than ") {
                let rest2 = &rest[p2 + "no more than ".len()..];
                let b_tok: String = rest2.chars().take_while(|c| c.is_ascii_digit() || *c == '-').collect();
                if let Ok(b) = b_tok.parse::<i64>() {
                    push((Some(a), Some(b)));
                }
            }
        }
    }
    // standalone range tokens and arithmetic ends
    for (i, w) in words.iter().enumerate() {
        if let Some((a_s, b_s)) = w.split_once('-') {
            if let (Ok(a), Ok(b)) = (a_s.parse::<i64>(), b_s.parse::<i64>()) {
                let prev_iso = i > 0 && words[i - 1] == "iso";
                let next_bytes = words.get(i + 1).is_some_and(|x| x == "bytes");
                if !prev_iso
                    && !next_bytes
                    && a <= b
                    && a_s.chars().next().is_some_and(|c| c.is_ascii_digit() || c == '-')
                    && b_s.chars().all(|c| c.is_ascii_digit())
                    && !b_s.is_empty()
                {
                    push((Some(a), Some(b)));
                }
            }
        }
        if w == "-" {
            if i > 0 {
                if let Some(a) = as_int_token(&words[i - 1]) {
                    let rest: Vec<&str> = words[i + 1..].iter().map(|x| x.as_str()).collect();
                    let joined = rest.join(" ");
                    let joined = joined.split('.').next().unwrap_or(&joined).trim();
                    if let Some(b) = parse_int_expr(joined) {
                        push((Some(a), Some(b)));
                    }
                }
            }
        }
    }
    // up to N characters
    if let Some(pos) = lower.find("up to ") {
        let rest = &lower[pos + "up to ".len()..];
        let n_tok: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !n_tok.is_empty() && rest[n_tok.len()..].trim_start().starts_with("characters") {
            if let Ok(n) = n_tok.parse::<i64>() {
                push((None, Some(n)));
            }
        }
    }
    if candidates.len() == 1 {
        let (a, b) = candidates[0];
        (
            a.map(|v| v.to_string()),
            b.map(|v| v.to_string()),
        )
    } else {
        (None, None)
    }
}


impl Type {
    fn new(s: &str) -> Self {
        Self::new_depth(s, 0)
    }

    fn new_depth(s: &str, depth: usize) -> Self {
        if depth > 64 {
            return Self::Object(s.to_string());
        }
        const ARRAY_OF: &[&str] = &["Array", "of"];

        fn types_from_sentence_ref(sentence: &SentenceRef, depth: usize) -> Vec<Type> {
            sentence
                .parts()
                .iter()
                .filter(|part| !part.as_inner().is_first_letter_lowercase())
                .map(|part| part.as_inner().as_str())
                .map(|t| Type::new_depth(t, depth + 1))
                .collect()
        }

        match s {
            "Integer" | "Int" => Self::Integer {
                default: None,
                min: None,
                max: None,
                one_of: vec![],
            },
            "String" => Self::String {
                default: None,
                min_len: None,
                max_len: None,
                one_of: vec![],
                const_value: None,
            },
            "Boolean" => Self::Bool { const_value: None, default: None },
            "True" => Self::Bool {
                const_value: Some(true),
                default: None,
            },
            "False" => Self::Bool {
                const_value: Some(false),
                default: None,
            },
            "Float" | "Float number" => Self::Float,
            _ => {
                let parser = Sentences::parse(s);
                if let Some(sentence) = parser.find(&["or"]) {
                    let types = types_from_sentence_ref(sentence, depth);
                    Self::Or(types)
                } else if let Some(sentence) = parser.find_and_crop(ARRAY_OF) {
                    let sentence = &sentence[2..];
                    let ty = if sentence.len() == 1 {
                        Self::new_depth(sentence.parts()[0].as_inner(), depth + 1)
                    } else if sentence.starts_with(ARRAY_OF) {
                        Self::new_depth(
                            &sentence
                                .parts()
                                .iter()
                                .map(|part| part.as_inner())
                                .join(" "),
                            depth + 1,
                        )
                    } else {
                        Self::Or(types_from_sentence_ref(sentence, depth))
                    };
                    Self::Array(Box::new(ty))
                } else {
                    Self::Object(s.to_string())
                }
            }
        }
    }

    fn new_with_description(
        s: &str,
        description: TypeParsingUnit,
        field_name: &str,
    ) -> Result<(Self, Vec<SemanticDiagnostic>)> {
        let min_max = sentence::parse_type_custom(Pattern::MinMax, description, |sentence| {
            let texts: Vec<String> = sentence.parts().iter().map(|part| part.as_inner().clone()).collect();
            // "Values between 1 and 100" / "between -5 and 5":
            // bounds are separate parts around "and".
            if let Some(pos) = texts
                .iter()
                .position(|t: &String| t.eq_ignore_ascii_case("between"))
            {
                let min = texts.get(pos + 1)?.to_string();
                if !texts.get(pos + 2).is_some_and(|t| t.eq_ignore_ascii_case("and")) {
                    return None;
                }
                let max = texts.get(pos + 3)?.to_string();
                return Some((min, max));
            }
            // The extraction window starts after the matched
            // "Values between" pattern: [min, "and", max].
            if texts.get(1).is_some_and(|t| t.eq_ignore_ascii_case("and")) {
                return Some((texts.first()?.clone(), texts.get(2)?.clone()));
            }
            // Hyphen form in a single part: "1-100", "-5-5", "x-y".
            let values = texts.first()?.clone();
            let sep = values
                .char_indices()
                .skip(1)
                .find(|(_, c)| *c == '-')
                .map(|(i, _)| i)?;
            Some((values[..sep].to_string(), values[sep + 1..].to_string()))
        })?;

        let plain_description = description.plain_text();
        let (min, max) = if let Some((min, max)) = min_max {
            (Some(min), Some(max))
        } else if s.to_ascii_lowercase().starts_with("array") {
            // Fallback ranges on Array fields describe element
            // count, not element values; applying them to the
            // inner type would invent constraints. The sentence
            // MinMax patterns above remain available for arrays.
            (None, None)
        } else {
            fallback_range(&plain_description)
        };
        let facts = extract_clause_facts(description, field_name)?;
        let facts_snapshot = facts.clone();
        let mut diagnostics = facts.diagnostics;
        // Unparsable range bounds ("between x-y characters") are a
        // diagnostic on this field, never an abort of the whole parse.
        let bound_ok = |b: &Option<String>| match b {
            None => true,
            Some(v) => {
                if s == "String" {
                    v.parse::<u64>().is_ok()
                } else {
                    v.parse::<i64>().is_ok()
                }
            }
        };
        let reversed = match (&min, &max) {
            (Some(a), Some(b)) => match (a.parse::<i64>(), b.parse::<i64>()) {
                (Ok(a), Ok(b)) => a > b,
                _ => false,
            },
            _ => false,
        };
        if !bound_ok(&min) || !bound_ok(&max) || reversed {
            diagnostics.push(SemanticDiagnostic {
                kind: "invalid-minmax",
                field: String::new(),
                owner: String::new(),
                message: format!(
                    "unparsable range bounds min={min:?} max={max:?}; kept unresolved"
                ),
            });
        }
        let min = if bound_ok(&min) && !reversed { min } else { None };
        let max = if bound_ok(&max) && !reversed { max } else { None };

        let resolve_default = |default: &Option<String>| -> Option<String> {
            default.clone()
        };
        let _ = resolve_default;

        let ty = match Type::new(s) {
            Type::Integer {
                default: type_default,
                min: type_min,
                max: type_max,
                one_of: type_one_of,
            } => {
                let const_enum = match const_enum(&plain_description) {
                    ConstEnum::Parsed(values) => Some(values),
                    ConstEnum::NotApplicable => None,
                    ConstEnum::Invalid(item) => {
                        diagnostics.push(SemanticDiagnostic {
                            kind: "invalid-numeric-enum",
                            field: String::new(),
                            owner: String::new(),
                            message: format!(
                                "unparsable numeric enum item {item:?}; kept unresolved"
                            ),
                        });
                        return Ok((
                            Type::Integer {
                                default: facts
                                    .default
                                    .as_deref()
                                    .and_then(|d| d.parse().ok())
                                    .or(type_default),
                                min: min.as_deref().and_then(|v| v.parse().ok()).or(type_min),
                                max: max.as_deref().and_then(|v| v.parse().ok()).or(type_max),
                                one_of: vec![],
                            },
                            diagnostics,
                        ));
                    }
                };
                let always_const: Option<i64> = {
                    let lower = plain_description.to_ascii_lowercase();
                    let mut found = None;
                    if let Some(pos) = lower.find("always be ") {
                        let rest = &lower[pos + "always be ".len()..];
                        let tok: String = rest
                            .chars()
                            .take_while(|c| c.is_ascii_digit() || *c == '-')
                            .collect();
                        if let Ok(v) = tok.parse::<i64>() {
                            if !tok.is_empty() {
                                found = Some(v);
                            }
                        }
                    }
                    if found.is_none() && lower.starts_with("always ") {
                        let rest = &lower["always ".len()..];
                        let tok: String = rest
                            .chars()
                            .take_while(|c| c.is_ascii_digit() || *c == '-')
                            .collect();
                        if let Ok(v) = tok.parse::<i64>() {
                            if !tok.is_empty() {
                                found = Some(v);
                            }
                        }
                    }
                    found
                };
                let mut one_of = if let Some(values) = const_enum {
                    values
                } else if let Some(v) = always_const {
                    vec![v]
                } else if !facts.enum_strings.is_empty() {
                    // Integer enums keep only digit-parseable items;
                    // quoted words in the same clause are prose.
                    facts
                        .enum_strings
                        .iter()
                        .filter_map(|x| x.parse::<i64>().ok())
                        .collect()
                } else {
                    type_one_of
                };
                if !one_of.is_empty() {
                    if let Some(pos) = plain_description.find("Pass ") {
                        let rest = &plain_description[pos + 5..];
                        let token: String =
                            rest.chars().take_while(|c| c.is_ascii_digit() || *c == '-').collect();
                        if let Ok(sentinel) = token.parse::<i64>() {
                            if !one_of.contains(&sentinel) {
                                one_of.push(sentinel);
                            }
                        }
                    }
                }

                Type::Integer {
                    // A prose "By default, ..." clause on an integer
                    // field (e.g. "By default, all photos...") is not a
                    // numeric default; ignore unparsable values.
                    default: facts
                        .default
                        .as_deref()
                        .and_then(|d| d.parse().ok())
                        .or(type_default),
                    min: min.as_deref().and_then(|v| v.parse().ok()).or(type_min),
                    max: max.as_deref().and_then(|v| v.parse().ok()).or(type_max),
                    one_of,
                }
            }
            Type::Bool {
                const_value: type_const,
                default: type_default,
            } => {
                if min.is_some() || max.is_some() {
                    diagnostics.push(SemanticDiagnostic {
                        kind: "facts-on-unsupported-type",
                        field: String::new(),
                        owner: String::new(),
                        message:
                            "semantic facts present but no supported type branch carries them; kept as prose"
                                .to_string(),
                    });
                }
                let parsed = facts
                    .default
                    .as_deref()
                    .and_then(|d| d.to_lowercase().parse().ok());
                bool_with_prose_default(
                    type_const,
                    type_default,
                    parsed,
                    facts.const_value.as_deref(),
                    &mut diagnostics,
                )
            }
            Type::String {
                default: type_default,
                min_len: type_min_len,
                max_len: type_max_len,
                one_of: type_one_if,
                const_value: type_const,
            } => {
                let has_enrichment = facts.const_value.is_some()
                    || facts.default.is_some()
                    || min.is_some()
                    || max.is_some()
                    || !facts.enum_strings.is_empty()
                    || facts.enumeration;
                if !has_enrichment {
                    Type::String {
                        default: type_default,
                        min_len: type_min_len,
                        max_len: type_max_len,
                        one_of: type_one_if,
                        const_value: type_const,
                    }
                } else {
                    let min_len = min.as_deref().and_then(|v| v.parse().ok()).or(type_min_len);
                    let max_len = max.as_deref().and_then(|v| v.parse().ok()).or(type_max_len);
                    if let Some(c) = &facts.const_value {
                        Type::String {
                            default: None,
                            min_len,
                            max_len,
                            one_of: vec![c.clone()],
                            const_value: Some(c.clone()),
                        }
                    } else if facts.enumeration {
                        Type::String {
                            default: facts.default.or(type_default),
                            min_len,
                            max_len,
                            one_of: if facts.enum_strings.is_empty() {
                                type_one_if
                            } else {
                                facts.enum_strings.clone()
                            },
                            const_value: type_const,
                        }
                    } else {
                        Type::String {
                            default: facts.default.or(type_default),
                            min_len,
                            max_len,
                            one_of: if facts.enum_strings.is_empty() {
                                type_one_if
                            } else {
                                facts.enum_strings.clone()
                            },
                            const_value: type_const,
                        }
                    }
                }
            }
            x => {
                let has_any_fact = facts_snapshot.const_value.is_some()
                    || facts_snapshot.default.is_some()
                    || !facts_snapshot.enum_strings.is_empty()
                    || facts_snapshot.enumeration
                    || min.is_some()
                    || max.is_some();
                let (ty, consumed) = apply_facts_to_type(
                    x,
                    &facts_snapshot,
                    &min,
                    &max,
                    &plain_description,
                    &mut diagnostics,
                    false,
                );
                if has_any_fact && !consumed {
                    diagnostics.push(SemanticDiagnostic {
                        kind: "facts-on-unsupported-type",
                        field: String::new(),
                        owner: String::new(),
                        message:
                            "semantic facts present but no supported type branch carries them; kept as prose"
                                .to_string(),
                    });
                }
                ty
            }
        };

        Ok((ty, diagnostics))
    }

    pub fn extract_from_text(text: TypeParsingUnit) -> Result<Self> {
        fn strip_plural_ending(mut s: &str) -> &str {
            if s.ends_with("es") {
                s = s.strip_suffix('s').unwrap_or(s);
            }

            s
        }

        fn extract_type(sentence: &SentenceRef, depth: usize) -> Option<Type> {
            if depth > 64 {
                return None;
            }
            const ARRAY: &str = "Array";
            const AN_ARRAY_OF: &[&str] = &["an", "array", "of"];
            const OTHERWISE: &[&str] = &["otherwise"];

            if sentence.contains(OTHERWISE) {
                let types = sentence
                    .parts()
                    .iter()
                    .filter(|part| !part.as_inner().is_first_letter_lowercase())
                    .map(SentenceRef::from_part)
                    .map(|s| extract_type(s, depth + 1))
                    .collect::<Option<_>>()?;
                Some(Type::Or(types))
            } else {
                let (pos, part) = sentence
                    .parts()
                    .iter()
                    .find_position(|part| !part.as_inner().is_first_letter_lowercase())?;
                let ty = part.as_inner();
                let ty = strip_plural_ending(ty);

                if ty == ARRAY {
                    let sentence = &sentence[pos + 1..];
                    let ty = extract_type(sentence, depth + 1)?;
                    Some(Type::Array(Box::new(ty)))
                } else if sentence[pos.saturating_sub(AN_ARRAY_OF.len())..].starts_with(AN_ARRAY_OF)
                {
                    let sentence = &sentence[pos..];
                    let ty = extract_type(sentence, depth + 1)?;
                    Some(Type::Array(Box::new(ty)))
                } else {
                    Some(Type::new(ty))
                }
            }
        }

        sentence::parse_type_custom(Pattern::ReturnType, text, |s| extract_type(s, 0))
            .transpose()
            .ok_or_else(|| ParseError::TypeExtractionFailed(text.plain_text()))?
    }

    pub fn maybe_file_to_send(&self) -> bool {
        match self {
            Type::Integer { .. } | Type::String { .. } | Type::Bool { .. } | Type::Float => false,
            Type::Or(types) => types.iter().any(Self::maybe_file_to_send),
            Type::Array(ty) => ty.maybe_file_to_send(),
            // Kinda bad, but the alternative is hardcoding every value
            // Another alternative is to store every type's description and use it
            // Because Bot API docs are inconsitent with it's types
            Type::Object(object) => object.starts_with("Input") && object != "InputPollOption",
        }
    }
}

#[derive(Debug, Copy, Clone)]
pub enum TypeParsingUnit<'a> {
    Element(&'a ElementRef<'a>),
    Description(&'a RawDescription<'a>),
}

impl TypeParsingUnit<'_> {
    fn sentences(self) -> Result<Vec<Sentence>> {
        match self {
            TypeParsingUnit::Element(elem) => elem.sentences(),
            TypeParsingUnit::Description(description) => description.sentences(),
        }
    }

    fn plain_text(self) -> String {
        match self {
            TypeParsingUnit::Element(elem) => elem.plain_text(),
            TypeParsingUnit::Description(description) => description.plain_text(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Object {
    pub name: String,
    pub description: String,
    pub description_md: String,
    pub description_links: Vec<DocLink>,
    pub data: ObjectData,
    pub docs_link: String,
}

#[derive(Debug, Clone)]
pub enum ObjectData {
    Fields(Vec<Field>),
    Elements(Vec<Type>),
    /// Object without fields or elements
    /// So we don't know what it will be in the future
    Unknown,
}

#[derive(Debug, Clone)]
pub struct Field {
    pub name: String,
    pub kind: Type,
    pub required: bool,
    pub description: String,
    pub description_md: String,
    pub links: Vec<DocLink>,
}

#[derive(Debug, Clone)]
pub struct Method {
    pub name: String,
    pub description: String,
    pub description_md: String,
    pub description_links: Vec<DocLink>,
    pub args: MethodArgs,
    pub return_type: Type,
    pub docs_link: String,
}

#[derive(Debug, Clone)]
pub enum MethodArgs {
    No,
    Yes(Vec<Argument>),
    WithMultipart(Vec<Argument>),
}

impl MethodArgs {
    fn new(args: Vec<Argument>) -> Self {
        if args
            .iter()
            .any(|arg| arg.is_file_to_upload_according_to_desc() || arg.kind.maybe_file_to_send())
        {
            Self::WithMultipart(args)
        } else if args.is_empty() {
            Self::No
        } else {
            Self::Yes(args)
        }
    }
}

#[derive(Debug, Clone)]
pub struct Argument {
    pub name: String,
    pub kind: Type,
    pub required: bool,
    pub description: String,
    pub description_md: String,
    pub links: Vec<DocLink>,
}

impl Argument {
    /// This is more reliable than checking the type
    fn is_file_to_upload_according_to_desc(&self) -> bool {
        self.description.contains("multipart/form-data")
    }
}

fn make_url_from_fragment(fragment: String) -> Result<String> {
    if !fragment.starts_with('#') {
        return Err(ParseError::InvalidFragment(fragment));
    }
    Ok(format!("{}{}", BOT_API_DOCS_URL, fragment))
}

/// A hyperlink inside a documented description: (link text, href as
/// written in the document). Descriptions are otherwise plain text, so
/// link targets must travel separately or doc generation loses them.
pub type DocLink = (String, String);

fn links_of_element(elem: &ElementRef) -> Vec<DocLink> {
    elem.descendants()
        .filter_map(ElementRef::wrap)
        .filter_map(|e| {
            let Node::Element(el) = e.value() else {
                return None;
            };
            if el.name() != "a" {
                return None;
            }
            let href = el.attr("href")?;
            Some((e.plain_text(), href.to_string()))
        })
        .collect()
}


/// Markdown rendering of a description element: inline formatting is
/// preserved (`<em>` -> `_x_`, `<strong>` -> `**x**`, `<code>` ->
/// `` `x` ``, `<a>` -> `[x]`), text otherwise verbatim. This is the
/// form doc generation consumes; `plain_text` remains for semantics.
fn markdown_of(node: ego_tree::NodeRef<'_, Node>) -> String {
    markdown_of_depth(node, 0)
}

fn markdown_of_depth(node: ego_tree::NodeRef<'_, Node>, depth: usize) -> String {
    if depth > 200 {
        // Bounded: flatten remaining subtree text iteratively.
        let mut out = String::new();
        let mut stack = vec![node];
        while let Some(n) = stack.pop() {
            if let Node::Text(t) = n.value() {
                out.push_str(&t.text);
            }
            for c in n.children() {
                stack.push(c);
            }
        }
        return out;
    }
    match node.value() {
        Node::Text(text) => text.text.clone(),
        Node::Element(elem) => {
            let inner: String =
                node.children().map(|c| markdown_of_depth(c, depth + 1)).collect();
            match elem.name() {
                "a" => format!("[{inner}]"),
                "em" | "i" => format!("_{inner}_"),
                "strong" | "b" => format!("**{inner}**"),
                "code" => format!("`{inner}`"),
                "br" => "\n".to_string(),
                "img" => elem.attr("alt").unwrap_or("").to_string(),
                _ => inner,
            }
        }
        _ => String::new(),
    }
}

fn markdown_of_element(elem: &ElementRef) -> String {
    elem.children().map(markdown_of).collect()
}

fn markdown_of_description(description: &RawDescription) -> String {
    description
        .0
        .iter()
        .map(markdown_of_element)
        .collect::<Vec<_>>()
        .join("\n")
}

fn links_of_description(description: &RawDescription) -> Vec<DocLink> {
    description
        .0
        .iter()
        .flat_map(links_of_element)
        .collect()
}

trait RawDescriptionExt {
    fn sentences(&self) -> Result<Vec<Sentence>>;

    fn plain_text(&self) -> String;
}

impl RawDescriptionExt for RawDescription<'_> {
    fn sentences(&self) -> Result<Vec<Sentence>> {
        self.0
            .iter()
            .map(ElementRef::sentences)
            .try_fold(Vec::new(), |mut acc, x| {
                acc.extend(x?);
                Ok(acc)
            })
    }

    fn plain_text(&self) -> String {
        self.0.iter().map(ElementRef::plain_text).join("\n")
    }
}

trait ElementRefParserExt {
    fn sentences(&self) -> Result<Vec<Sentence>>;

    fn a_href(&self) -> Result<String>;
}

impl ElementRefParserExt for ElementRef<'_> {
    fn sentences(&self) -> Result<Vec<Sentence>> {
        sentence::parse_node(*self.deref())
    }

    fn a_href(&self) -> Result<String> {
        for edge in self.traverse() {
            if let Edge::Open(node) = edge {
                if let Node::Element(elem) = node.value() {
                    if elem.name() == "a" {
                        return elem.a_href();
                    }
                }
            }
        }

        Err(ParseError::MissingHref)
    }
}

trait ElementExt {
    fn a_href(&self) -> Result<String>;
}

impl ElementExt for Element {
    fn a_href(&self) -> Result<String> {
        self.attr("href")
            .map(str::to_string)
            .ok_or(ParseError::MissingHref)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn or_type() {
        let ty = Type::new("Integer or String");
        assert_eq!(
            ty,
            Type::Or(vec![
                Type::Integer {
                    default: None,
                    min: None,
                    max: None,
                    one_of: vec![],
                },
                Type::String {
                    default: None,
                    min_len: None,
                    max_len: None,
                    one_of: vec![],
                    const_value: None,
                }
            ])
        )
    }

    #[test]
    fn bool_const_and_default_stay_separate() {
        // True cell, no prose: const only.
        let mut diags = Vec::new();
        assert_eq!(
            bool_with_prose_default(Some(true), None, None, None, &mut diags),
            Type::Bool { const_value: Some(true), default: None }
        );
        assert!(diags.is_empty(), "{diags:?}");
        // True cell + agreeing prose default: const is not lost.
        let mut diags = Vec::new();
        assert_eq!(
            bool_with_prose_default(Some(true), None, Some(true), None, &mut diags),
            Type::Bool { const_value: Some(true), default: None }
        );
        assert!(diags.is_empty(), "agreeing prose must not diagnose: {diags:?}");
        // True cell + conflicting prose default: diagnosed, const kept.
        let mut diags = Vec::new();
        assert_eq!(
            bool_with_prose_default(Some(true), None, Some(false), None, &mut diags),
            Type::Bool { const_value: Some(true), default: None }
        );
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].kind, "conflicting-const");
        assert!(
            diags[0].message.contains("conflicts with prose default false"),
            "{diags:?}"
        );
        // Boolean cell (no const) + prose default: default only.
        let mut diags = Vec::new();
        assert_eq!(
            bool_with_prose_default(None, None, Some(true), None, &mut diags),
            Type::Bool { const_value: None, default: Some(true) }
        );
        assert!(diags.is_empty(), "{diags:?}");
        // Boolean cell, no prose default anywhere: both stay empty.
        let mut diags = Vec::new();
        assert_eq!(
            bool_with_prose_default(None, None, None, None, &mut diags),
            Type::Bool { const_value: None, default: None }
        );
        assert!(diags.is_empty(), "{diags:?}");
        // Boolean cell + prose const ("always false"): diagnosed
        // as unsupported-type and kept as prose (conditional prose
        // consts cannot be distinguished at clause level), never
        // silently dropped and never promoted to an unconditional const.
        let mut diags = Vec::new();
        assert_eq!(
            bool_with_prose_default(None, None, None, Some("false"), &mut diags),
            Type::Bool { const_value: None, default: None }
        );
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].kind, "facts-on-unsupported-type");
        // True cell + conflicting prose const: diagnosed, cell const kept.
        let mut diags = Vec::new();
        assert_eq!(
            bool_with_prose_default(Some(true), None, None, Some("false"), &mut diags),
            Type::Bool { const_value: Some(true), default: None }
        );
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].kind, "conflicting-const");
        assert!(
            diags[0].message.contains("conflicts with prose const false"),
            "{diags:?}"
        );
        // Boolean cell + unparseable prose const: diagnosed, dropped.
        let mut diags = Vec::new();
        assert_eq!(
            bool_with_prose_default(None, None, None, Some("banana"), &mut diags),
            Type::Bool { const_value: None, default: None }
        );
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].kind, "facts-on-unsupported-type");
    }

    #[test]
    fn bool_type_cells_keep_const_separate_from_default() {
        assert_eq!(
            Type::new("True"),
            Type::Bool { const_value: Some(true), default: None }
        );
        assert_eq!(
            Type::new("Boolean"),
            Type::Bool { const_value: None, default: None }
        );
        assert_eq!(
            Type::new("False"),
            Type::Bool { const_value: Some(false), default: None }
        );
        // Nested bool const survives Array/Or cell construction.
        assert_eq!(
            Type::new("Array of True"),
            Type::Array(Box::new(Type::Bool {
                const_value: Some(true),
                default: None
            }))
        );
        assert_eq!(
            Type::new("True or String"),
            Type::Or(vec![
                Type::Bool { const_value: Some(true), default: None },
                Type::String {
                    default: None,
                    min_len: None,
                    max_len: None,
                    one_of: vec![],
                    const_value: None,
                }
            ])
        );
    }

    #[test]
    fn array_of_type() {
        let ty = Type::new("Array of PhotoSize");
        assert_eq!(
            ty,
            Type::Array(Box::new(Type::Object("PhotoSize".to_string())))
        );
    }

    #[test]
    fn array_of_array_type() {
        let ty = Type::new("Array of Array of PhotoSize");
        assert_eq!(
            ty,
            Type::Array(Box::new(Type::Array(Box::new(Type::Object(
                "PhotoSize".to_string()
            )))))
        );
    }
}
