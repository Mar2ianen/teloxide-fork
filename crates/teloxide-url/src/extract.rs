//! Generic URL syntax (delegated to WHATWG `url`) and bounded plain-text
//! extraction of URLs, e-mail addresses, mentions, hashtags, cashtags and
//! bot commands.
//!
//! The extraction matcher rules port the pinned TDLib `find_entities`
//! matchers (`td/telegram/MessageEntity.cpp` at
//! `f10611ee1f03f91ddae8185483a1ccfd3d664668`): mentions, bot commands
//! (including the addressed recipient), hashtags, cashtags and
//! `is_email_address`. Deviations from TDLib are listed in `SPEC.md` at the
//! crate root; the committed differential corpus is enforced by
//! `tests/differential_417.rs`.

use std::ops::Range;

use url::Url;

/// Hard input/output bounds, deliberately independent of the application.
pub const MAX_TEXT_BYTES: usize = 32 * 1024;
/// Maximum length of a single URL accepted by [`parse_url`].
pub const MAX_URL_BYTES: usize = 4096;
/// Maximum number of extracted items returned by [`find`] / [`find_urls`].
pub const MAX_ITEMS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Url,
    /// An e-mail address recognized by the TDLib `is_email_address` rules.
    Email,
    Mention,
    /// Native Telegram text_mention identifies an actual user (not a guessed
    /// ID).
    UserId(u64),
    Hashtag,
    Cashtag,
    BotCommand,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    VisibleText,
    TelegramEntity,
    RichMessage,
    Qr,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// URL target or literal mention/tag/command. Never auto-follow or log
    /// unredacted.
    ///
    /// For an addressed bot command the value includes the recipient, e.g.
    /// `/start@some_bot` (matching TDLib entity spans); split at the last
    /// `@` if only the command name is needed.
    pub value: String,
    pub kind: Kind,
    pub source: Source,
    /// Byte range within the original visible text; absent for hidden/Rich
    /// targets.
    pub span: Option<Range<usize>>,
    /// Display text for links whose actual URL differs from what the user sees.
    pub label: Option<String>,
    /// Strict `tg://emoji?id=` candidate on an addressed Telegram URL entity
    /// or rich URL node. It does not validate the label or grant an exemption.
    pub custom_emoji_fallback_id: Option<u64>,
}

impl Found {
    pub fn new(value: impl Into<String>, kind: Kind) -> Self {
        Self {
            value: value.into(),
            kind,
            source: Source::VisibleText,
            span: None,
            label: None,
            custom_emoji_fallback_id: None,
        }
    }
}

/// Parse with the WHATWG `url` crate without any scheme restriction.
///
/// This is the generic-syntax authority shared with wire types; Telegram
/// scheme policy lives in [`parse_url`] and `telegram`.
pub fn parse_whatwg_url(raw: &str) -> Result<Url, url::ParseError> {
    Url::parse(raw)
}

/// Parses HTTP(S) and Telegram URI schemes; bare hostnames get `https://`.
/// An unknown or invalid scheme is *not* rewritten into a valid web URL.
/// Parsing != safety checking.
pub fn parse_url(raw: &str) -> Option<Url> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > MAX_URL_BYTES || raw.chars().any(char::is_whitespace) {
        return None;
    }
    // A scheme-like prefix (`mailto:`, `foo:`) that is not http/https/tg
    // must not be silently rewritten into an https URL; host:port forms
    // (`example.org:8080`) keep the https fallback because a digit
    // follows the colon.
    let colon = raw.find(':');
    let slash = raw.find(['/', '?', '#']).unwrap_or(usize::MAX);
    let leading_colon = colon.filter(|&c| crate::url_prefix_policy::leading_scheme_colon(c, slash));
    if let Some(colon) = leading_colon {
        let prefix = &raw[..colon];
        let rest = &raw[colon + 1..];
        let scheme_shaped = prefix.as_bytes()[0].is_ascii_alphabetic()
            && prefix.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'));
        let port_like = rest.as_bytes().first().is_some_and(|b| b.is_ascii_digit());
        let allowed = prefix.eq_ignore_ascii_case("http")
            || prefix.eq_ignore_ascii_case("https")
            || prefix.eq_ignore_ascii_case("tg");
        if scheme_shaped && !port_like && !allowed {
            return None;
        }
    }
    // Delimiters in the path, query, or fragment do not supply a scheme.
    let absolute = raw.get(..3).is_some_and(|s| s.eq_ignore_ascii_case("tg:"))
        || leading_colon.is_some_and(|colon| raw[colon + 1..].starts_with("//"));
    let parsed = if absolute {
        Url::parse(raw).ok()?
    } else {
        Url::parse(&format!("https://{raw}")).ok()?
    };
    match parsed.scheme() {
        "http" | "https" if parsed.host_str().is_some() => Some(parsed),
        "tg" if !parsed.path().is_empty() || parsed.host_str().is_some() => Some(parsed),
        _ => None,
    }
}

/// Canonicalize a URL for comparison: WHATWG parse via [`parse_url`] with the
/// fragment removed (TDLib truncates links at `#`). Returns `None` if the
/// canonical spelling exceeds [`MAX_URL_BYTES`], so every result can enter
/// the same normalization again.
pub fn normalize_url(raw: &str) -> Option<Url> {
    let mut url = parse_url(raw)?;
    url.set_fragment(None);
    (url.as_str().len() <= MAX_URL_BYTES).then_some(url)
}

/// Whether `s` is an e-mail address under the pinned TDLib
/// `is_email_address` rules (ASCII local part in `.`/`+` separated segments,
/// 2..=7 domain labels, alphabetic TLD of 2..=8 chars).
pub fn is_email_address(s: &str) -> bool {
    let Some((userdata, domain)) = s.split_once('@') else {
        return false;
    };
    if domain.is_empty() || domain.contains('@') {
        return false;
    }
    if userdata.is_empty() || userdata.len() > 512 {
        return false;
    }
    let mut prev = 0usize;
    let mut part_count = 0usize;
    for (i, b) in userdata.bytes().enumerate() {
        if b == b'.' || b == b'+' {
            if i - prev >= 27 {
                return false;
            }
            part_count += 1;
            prev = i + 1;
        } else if !(b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
            return false;
        }
    }
    part_count += 1;
    if part_count >= 12 {
        return false;
    }
    let last_len = userdata.len() - prev;
    if last_len == 0 || last_len >= 36 {
        return false;
    }
    let labels: Vec<&str> = domain.split('.').collect();
    if labels.len() <= 1 || labels.len() > 7 {
        return false;
    }
    let tld = labels[labels.len() - 1];
    if tld.len() <= 1 || tld.len() >= 9 || !tld.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    for part in &labels[..labels.len() - 1] {
        if part.is_empty() || part.len() >= 31 {
            return false;
        }
        if !part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
            return false;
        }
        let first = part.as_bytes()[0];
        let last = part.as_bytes()[part.len() - 1];
        if !first.is_ascii_alphanumeric() || !last.is_ascii_alphanumeric() {
            return false;
        }
    }
    true
}

fn bounded(text: &str) -> &str {
    let mut end = text.len().min(MAX_TEXT_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn is_bad_token_end(c: char) -> bool {
    matches!(c, '.' | ':' | ',' | ';' | '(' | '\'' | '?' | '!' | '`')
}

/// Trim trailing sentence punctuation and unbalanced closing delimiters
/// from `text[start..end]`, returning the new end.
fn trim_token_end(text: &str, start: usize, mut end: usize) -> usize {
    while end > start {
        let prev = text[..end].chars().next_back().unwrap_or('\0');
        if is_bad_token_end(prev) {
            end -= prev.len_utf8();
            continue;
        }
        let (open, close) = match prev {
            ')' => ('(', ')'),
            ']' => ('[', ']'),
            '}' => ('{', '}'),
            _ => break,
        };
        let slice = &text[start..end];
        if slice.matches(close).count() > slice.matches(open).count() {
            end -= 1;
        } else {
            break;
        }
    }
    end
}

fn token_end(text: &str, start: usize) -> usize {
    text[start..]
        .char_indices()
        .find(|(_, c)| {
            c.is_whitespace()
                || c.is_control()
                || matches!(c, '<' | '>' | '"' | '\'' | '`' | '\u{ab}' | '\u{bb}')
        })
        .map_or(text.len(), |(i, _)| start + i)
}

/// Byte offset of the `:` starting an invalid port in an http(s) candidate,
/// following TDLib `match_urls`: the port must be digits, at most 5 wide
/// after stripping leading zeros, with value <= 65535.
fn invalid_port_cut(candidate: &str) -> Option<usize> {
    let after_scheme = candidate.find("://").map_or(0, |i| i + 3);
    let rest = &candidate[after_scheme..];
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..host_end];
    let colon = authority.rfind(':')?;
    // Userinfo may contain ':' too; the port colon is the last one before
    // the path, but only when what follows up to host_end is all digits or
    // empty / non-numeric garbage TDLib would not consume as a port.
    let port = &authority[colon + 1..];
    let trimmed = port.trim_start_matches('0');
    let valid = !trimmed.is_empty()
        && trimmed.len() <= 5
        && trimmed.bytes().all(|b| b.is_ascii_digit())
        && trimmed.parse::<u32>().is_ok_and(|v| v <= 65535);
    if valid {
        None
    } else {
        Some(after_scheme + colon)
    }
}

fn is_bracket_host(candidate: &str) -> bool {
    candidate.split_once("://").is_some_and(|(_, rest)| rest.starts_with('['))
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Prio {
    Scheme = 0,
    Email = 1,
    Bare = 2,
}

fn collect_url_candidates(text: &str) -> Vec<Found> {
    let mut raw: Vec<(usize, usize, Prio, Kind)> = Vec::new();
    let lower = text.to_ascii_lowercase();

    // --- Explicit schemes: http://, https://, ftp://, tg:// -----------------
    // Extraction follows the TDLib protocol set (match_urls accepts ftp;
    // match_tg_urls requires `tg://`). `parse_url` remains the stricter
    // http/https/tg policy authority; bare `tg:` without `//` parses there
    // but is not extracted.
    let mut scheme_starts: Vec<usize> = Vec::new();
    for needle in ["https://", "http://", "ftp://", "tg://"] {
        let mut from = 0;
        while let Some(pos) = lower[from..].find(needle) {
            scheme_starts.push(from + pos);
            from += pos + needle.len();
        }
    }
    scheme_starts.sort_unstable();
    scheme_starts.dedup();
    for start in scheme_starts {
        // No word-boundary requirement: TDLib's protocol scan accepts a
        // scheme name that directly follows other protocol-symbols
        // (`xhttps://...` extracts from `https`), unlike the removed
        // starter/linkify boundary policy.
        let raw_end = token_end(text, start);
        let end = if lower[start..].starts_with("tg://") {
            // match_tg_urls trims only bad end chars, never balanced
            // closers: `tg://resolve?domain=alice)` keeps the ')'.
            let mut e = raw_end;
            while e > start {
                let prev = text[..e].chars().next_back().unwrap_or('\0');
                if is_bad_token_end(prev) {
                    e -= prev.len_utf8();
                } else {
                    break;
                }
            }
            e
        } else {
            trim_token_end(text, start, raw_end)
        };
        if end <= start {
            continue;
        }
        let candidate = &text[start..end];
        // Extraction mirrors TDLib find_entities, which does not detect
        // bracketed IP-literal URLs; parse_url still accepts them. This
        // closes the ipv6-deliberate-extension corpus divergence.
        if is_bracket_host(candidate) {
            continue;
        }
        let scheme_ok = if lower[start..].starts_with("ftp://") {
            parse_whatwg_url(candidate).is_ok_and(|u| u.scheme() == "ftp" && u.host_str().is_some())
        } else {
            parse_url(candidate).is_some()
        };
        if scheme_ok {
            raw.push((start, end, Prio::Scheme, Kind::Url));
        } else if lower[start..].starts_with("http://") || lower[start..].starts_with("https://") {
            // TDLib drops an invalid port (non-numeric, or numeric value
            // > 65535 after leading-zero stripping) and ends the URL at
            // the host: `https://example.org:99999/` extracts as
            // `https://example.org`.
            if let Some(cut) = invalid_port_cut(candidate) {
                if parse_url(&candidate[..cut]).is_some() {
                    raw.push((start, start + cut, Prio::Scheme, Kind::Url));
                }
            }
        }
    }

    // --- Bare hostnames and e-mail addresses --------------------------------
    let is_delim = |c: char| {
        c.is_whitespace()
            || c.is_control()
            || matches!(
                c,
                '<' | '>'
                    | '"'
                    | '\''
                    | '`'
                    | '('
                    | ')'
                    | '['
                    | ']'
                    | '{'
                    | '}'
                    | '\u{ab}'
                    | '\u{bb}'
            )
    };
    let mut run_start: Option<usize> = None;
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (i, c) in text.char_indices() {
        if is_delim(c) {
            if let Some(s) = run_start.take() {
                runs.push((s, i));
            }
        } else if run_start.is_none() {
            run_start = Some(i);
        }
    }
    if let Some(s) = run_start {
        runs.push((s, text.len()));
    }

    for (rs, re) in runs {
        if raw.iter().any(|(s, e, _, _)| rs < *e && *s < re) {
            continue;
        }
        // Trim leading/trailing sentence punctuation.
        let mut s = rs;
        while s < re && is_bad_token_end(text[s..].chars().next().unwrap_or(' ')) {
            s += text[s..].chars().next().map_or(1, |c| c.len_utf8());
        }
        let e = trim_token_end(text, s, re);
        if e <= s {
            continue;
        }
        let run = &text[s..e];
        if run.contains("://") || run.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("tg:")) {
            continue;
        }
        // E-mail: mailto: prefix or a bare local@domain token (TDLib scans
        // the user-data part before `@` as one candidate).
        let email_span = find_email_span(text, s, e);
        if let Some((es, ee)) = email_span {
            raw.push((es, ee, Prio::Email, Kind::Email));
            continue;
        }
        if is_valid_bare_url(run) && parse_url(run).is_some() {
            raw.push((s, e, Prio::Bare, Kind::Url));
            continue;
        }
        // TDLib drops an invalid port on bare candidates too:
        // `example.org:99999` extracts as `example.org`.
        if let Some(cut) = invalid_port_cut(run) {
            let prefix = &run[..cut];
            if is_valid_bare_url(prefix) && parse_url(prefix).is_some() {
                raw.push((s, s + cut, Prio::Bare, Kind::Url));
                continue;
            }
        }
        // Domain-suffix restart, mirroring match_urls scanning from each
        // '.': in `a%40b.com` the candidate starting after '%' is
        // `40b.com`. Try suffixes at non-domain boundaries, longest first.
        // Gated on separator bytes that can precede a domain restart, so
        // ordinary words never pay for suffix validation attempts.
        if !(run.contains('%') || run.contains('=')) {
            continue;
        }
        let mut idx = s + text[s..].chars().next().map_or(1, |c| c.len_utf8());
        while idx < e {
            let prev = text[..idx].chars().next_back().unwrap_or(' ');
            let boundary = !(prev.is_alphanumeric() || matches!(prev, '.' | '-' | '_' | '~' | '@'));
            if boundary {
                let suffix = &run[idx - s..];
                if is_valid_bare_url(suffix) && parse_url(suffix).is_some() {
                    raw.push((idx, e, Prio::Bare, Kind::Url));
                    break;
                }
            }
            idx += 1;
            while idx < e && !text.is_char_boundary(idx) {
                idx += 1;
            }
        }
    }

    raw.sort_by_key(|(s, _, p, _)| (*s, *p));
    let mut out: Vec<Found> = Vec::new();
    for (s, e, _, kind) in raw {
        if out.iter().any(|f: &Found| f.span.as_ref().is_some_and(|sp| s < sp.end && sp.start < e))
        {
            continue;
        }
        out.push(Found {
            value: text[s..e].to_owned(),
            kind,
            source: Source::VisibleText,
            span: Some(s..e),
            label: None,
            custom_emoji_fallback_id: None,
        });
        if out.len() >= MAX_ITEMS {
            break;
        }
    }
    out
}

fn find_email_span(text: &str, start: usize, end: usize) -> Option<(usize, usize)> {
    let run = &text[start..end];
    let lower_prefix = run.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("mailto:"));
    let search_from = if lower_prefix { start + 7 } else { start };
    let slice = &text[search_from..end];
    let at_rel = slice.find('@')?;
    let at = search_from + at_rel;
    let mut s = at;
    while s > search_from {
        let prev = text[..s].chars().next_back()?;
        if prev.is_ascii_alphanumeric() || matches!(prev, '.' | '_' | '%' | '+' | '-') {
            s -= prev.len_utf8();
        } else {
            break;
        }
    }
    // TDLib `match_urls` restart rule: when the local part contains a '.'
    // before a '+', the earlier domain-like candidate (`first.last`) is
    // consumed (and later dropped by fix_url) and scanning restarts at the
    // '+', so `first.last+tag@host` yields the e-mail span `+tag@host`
    // (corpus-417 extra_19 pins this). Without a dot before the '+', the
    // whole local part is included (`a+b@host`, `first+tag@host`).
    let local = &text[s..at];
    if let Some(plus) = local.find('+') {
        if local[..plus].contains('.') {
            s += plus;
        }
    }
    let mut e = at + 1;
    while e < end {
        let c = text[e..].chars().next()?;
        // '_' is a domain symbol in TDLib's candidate scan; including it
        // makes `a@b.com_` correctly fail is_email_address instead of
        // emitting the clean prefix.
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
            e += c.len_utf8();
        } else {
            break;
        }
    }
    // Trailing dot is sentence punctuation, not part of the address.
    while e > at + 1 && text[..e].ends_with('.') {
        e -= 1;
    }
    // A second '@' makes the whole token neither e-mail nor URL in TDLib
    // (`a@b.com@alice` yields no entity).
    if text[e..end].starts_with('@') {
        return None;
    }
    if s < e && is_email_address(&text[s..e]) {
        Some((s, e))
    } else {
        None
    }
}

fn is_valid_bare_url(run: &str) -> bool {
    if run.len() < 3 || run.len() > MAX_URL_BYTES {
        return false;
    }
    let hostport = run.split(['/', '?', '#']).next().unwrap_or("");
    // An empty userinfo part (`@b.com`) is not a URL candidate (TDLib
    // rejects a candidate whose user-data part before '@' is empty).
    if hostport.starts_with('@') {
        return false;
    }
    let host = hostport.rsplit('@').next().unwrap_or(hostport);
    let host = host.split(':').next().unwrap_or(host);
    if host.starts_with('[') || !host.contains('.') {
        return false;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    for label in &labels {
        if label.is_empty() || label.len() > 63 {
            return false;
        }
        // TDLib fix_url rejects labels ending in '-'; leading '-' is
        // tolerated (e.g. the host part of `a@-b.com`).
        if label.ends_with('-') {
            return false;
        }
        // Domain labels: unicode letters/digits or hyphen (no underscore).
        if !label.chars().all(|c| c.is_alphanumeric() || c == '-') {
            return false;
        }
    }
    let tld = labels[labels.len() - 1];
    if tld.bytes().all(|b| b.is_ascii_digit()) {
        // Numeric TLD: only a dotted-quad IPv4 host is a bare URL.
        return labels.len() == 4
            && labels.iter().all(|l| {
                !l.is_empty()
                    && l.len() <= 3
                    && l.bytes().all(|b| b.is_ascii_digit())
                    && (l.len() == 1 || !l.starts_with('0'))
                    && l.parse::<u16>().is_ok_and(|n| n <= 255)
            });
    }
    if tld.chars().count() < 2 {
        return false;
    }
    if let Some(rest) = tld.strip_prefix("xn--") {
        return !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    }
    // Bare candidates require a common TLD (TDLib fix_url); scheme URLs do
    // not go through this function.
    is_common_tld(tld)
}

/// Pinned-TDLib `is_common_tld`: table lookup, with its case quirk —
/// lowercasing must change more than just the first character for a
/// mixed-case TLD to qualify (`Com` is rejected, `coM` is accepted as
/// `com`). The table itself lives in `tlds.rs`.
fn is_common_tld(tld: &str) -> bool {
    let lower = tld.to_lowercase();
    if lower == tld {
        return crate::tlds::COMMON_TLDS.binary_search(&tld).is_ok();
    }
    // Reject when only the first character's case differs.
    let mut tld_chars = tld.chars();
    let mut lower_chars = lower.chars();
    let same_tail = match (tld_chars.next(), lower_chars.next()) {
        (Some(_), Some(_)) => tld_chars.as_str() == lower_chars.as_str(),
        _ => false,
    };
    if same_tail {
        return false;
    }
    crate::tlds::COMMON_TLDS.binary_search(&lower.as_str()).is_ok()
}

pub fn find_urls(text: &str) -> Vec<Found> {
    collect_url_candidates(bounded(text)).into_iter().filter(|f| f.kind == Kind::Url).collect()
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_hashtag_letter(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '\u{200c}' || c == '\u{b7}'
}

fn is_ascii_alnum_us(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Finds URLs, e-mail addresses, mentions, hashtags, cashtags and bot
/// commands in ordinary text. Native Telegram entities remain
/// authoritative; this is a fallback for unmarked text / OCR / QR.
pub fn find(text: &str) -> Vec<Found> {
    let text = bounded(text);
    let mut found = collect_url_candidates(text);
    // Char index for the TDLib-style matchers: Vec<(byte_pos, char)>.
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let at = |i: usize| chars.get(i).map(|&(_, c)| c);
    let byte_at = |i: usize| chars.get(i).map_or(text.len(), |&(b, _)| b);

    macro_rules! push_found {
        ($start:expr, $end:expr, $kind:expr) => {{
            let s = byte_at($start);
            let e = byte_at($end);
            let overlaps = found
                .iter()
                .any(|f: &Found| f.span.as_ref().is_some_and(|sp| sp.start < e && s < sp.end));
            if e > s && !overlaps {
                found.push(Found {
                    value: text[s..e].to_owned(),
                    kind: $kind,
                    source: Source::VisibleText,
                    span: Some(s..e),
                    label: None,
                    custom_emoji_fallback_id: None,
                });
            }
        }};
    }

    for i in 0..chars.len() {
        let c = chars[i].1;
        match c {
            '@' => {
                // TDLib match_mentions: (?<=\B)@([a-zA-Z0-9_]{2,32})(?=\b),
                // then find_mentions drops 2..3-char names except
                // gif/nft/pic/ufc/vid.
                if i > 0 && is_word_char(chars[i - 1].1) {
                    continue;
                }
                let mut j = i + 1;
                while at(j).is_some_and(is_ascii_alnum_us) {
                    j += 1;
                }
                let name_len = j - (i + 1);
                if !(2..=32).contains(&name_len) {
                    continue;
                }
                if at(j).is_some_and(is_word_char) {
                    continue;
                }
                if name_len < 4 {
                    let name: String = chars[i + 1..j].iter().map(|&(_, ch)| ch).collect();
                    if !matches!(
                        name.to_ascii_lowercase().as_str(),
                        "gif" | "nft" | "pic" | "ufc" | "vid"
                    ) {
                        continue;
                    }
                }
                push_found!(i, j, Kind::Mention);
            }
            '/' => {
                // TDLib match_bot_commands: /([a-zA-Z0-9_]{1,64})
                // (?:@([a-zA-Z0-9_]{3,32}))? with word/'/'<'/'>' guards.
                if i > 0 {
                    let prev = chars[i - 1].1;
                    if is_word_char(prev) || matches!(prev, '/' | '<' | '>') {
                        continue;
                    }
                }
                let mut j = i + 1;
                while at(j).is_some_and(is_ascii_alnum_us) {
                    j += 1;
                }
                let cmd_len = j - (i + 1);
                if cmd_len == 0 || cmd_len > 64 {
                    continue;
                }
                let mut end = j;
                if at(j) == Some('@') {
                    let mut k = j + 1;
                    while at(k).is_some_and(is_ascii_alnum_us) {
                        k += 1;
                    }
                    let recip_len = k - (j + 1);
                    if !(3..=32).contains(&recip_len) {
                        continue;
                    }
                    end = k;
                }
                if at(end).is_some_and(|n| is_word_char(n) || matches!(n, '/' | '<' | '>')) {
                    continue;
                }
                push_found!(i, end, Kind::BotCommand);
            }
            '#' => {
                if i > 0 && is_hashtag_letter(chars[i - 1].1) {
                    continue;
                }
                let mut j = i + 1;
                let mut was_letter = false;
                while at(j).is_some_and(is_hashtag_letter) {
                    was_letter |= at(j).is_some_and(|ch| ch.is_alphabetic());
                    j += 1;
                }
                let run_len = j - (i + 1);
                if run_len == 0 || !was_letter {
                    continue;
                }
                let mut end = if run_len > 256 { i + 1 + 256 } else { j };
                if end == j && at(j) == Some('@') {
                    let mut k = j + 1;
                    while at(k).is_some_and(is_ascii_alnum_us) && k - (j + 1) < 32 {
                        k += 1;
                    }
                    if k - (j + 1) >= 3 {
                        end = k;
                    }
                }
                if at(end) == Some('#') {
                    continue;
                }
                push_found!(i, end, Kind::Hashtag);
            }
            '$' => {
                // TDLib match_cashtags: $(1INCH|[A-Z]{1,8})(?:@name{3,32})?
                if i > 0 && (is_hashtag_letter(chars[i - 1].1) || chars[i - 1].1 == '$') {
                    continue;
                }
                let mut j = i + 1;
                if text[byte_at(j)..].starts_with("1INCH") {
                    j += 5;
                } else {
                    while at(j).is_some_and(|ch| ch.is_ascii_uppercase()) {
                        j += 1;
                    }
                }
                let tag_len = j - (i + 1);
                if tag_len == 0 || tag_len > 8 {
                    continue;
                }
                let mut end = j;
                if at(j) == Some('@') {
                    let mut k = j + 1;
                    while at(k).is_some_and(is_ascii_alnum_us) {
                        k += 1;
                    }
                    let suf_len = k - (j + 1);
                    if (3..=32).contains(&suf_len) {
                        end = k;
                    }
                }
                if at(end).is_some_and(|n| is_hashtag_letter(n) || n == '$') {
                    continue;
                }
                push_found!(i, end, Kind::Cashtag);
            }
            _ => {}
        }
    }

    found.sort_by_key(|v| v.span.as_ref().map_or(usize::MAX, |s| s.start));
    found.truncate(MAX_ITEMS);
    found
}

/// Convert Telegram's UTF-16 offsets to Rust byte offsets, safely.
pub fn utf16_range(text: &str, offset: usize, length: usize) -> Option<Range<usize>> {
    let end = offset.checked_add(length)?;
    fn at(text: &str, target: usize) -> Option<usize> {
        let mut units = 0usize;
        for (byte, c) in text.char_indices() {
            if units == target {
                return Some(byte);
            }
            units = units.checked_add(c.len_utf16())?;
            if units > target {
                return None;
            }
        }
        (units == target).then_some(text.len())
    }
    Some(at(text, offset)?..at(text, end)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16_len(s: &str) -> usize {
        s.encode_utf16().count()
    }

    #[test]
    fn unicode_entity_offsets() {
        assert_eq!(utf16_range("😺привет", 2, 6), Some(4..16));
        assert_eq!(utf16_range("😺привет", 1, 2), None);
    }

    #[test]
    fn target_host_not_fake_prefix() {
        assert_eq!(
            parse_url("https://t.me@evil.example/").unwrap().host_str(),
            Some("evil.example")
        );
    }

    #[test]
    fn embedded_scheme_tokens_do_not_supply_a_schemeless_urls_scheme() {
        for (raw, expected) in [
            ("example.org/docs/https://guide", "https://example.org/docs/https://guide"),
            (
                "example.org/callback?next=https://example.org",
                "https://example.org/callback?next=https://example.org",
            ),
            (
                "example.org:8080/a?next=http://example.org",
                "https://example.org:8080/a?next=http://example.org",
            ),
            (
                "example.org/help#see=https://example.org",
                "https://example.org/help#see=https://example.org",
            ),
            (
                "HTTP://EXAMPLE.ORG/?next=https://example.org",
                "http://example.org/?next=https://example.org",
            ),
            ("TG:resolve?domain=alice", "tg:resolve?domain=alice"),
            ("tg://resolve?domain=alice", "tg://resolve?domain=alice"),
        ] {
            assert_eq!(parse_url(raw).as_ref().map(Url::as_str), Some(expected), "{raw}");
            let normalized = expected.split('#').next().unwrap();
            assert_eq!(normalize_url(raw).as_ref().map(Url::as_str), Some(normalized), "{raw}");
            assert_eq!(normalize_url(normalized).as_ref().map(Url::as_str), Some(normalized));
        }

        for unsupported in
            ["ftp://example.org/path", "other://example.org", "mailto:hello@example.org"]
        {
            assert!(parse_url(unsupported).is_none(), "{unsupported}");
            assert!(normalize_url(unsupported).is_none(), "{unsupported}");
        }
    }

    #[test]
    fn finds_custom_tg_uris_without_web_scheme() {
        assert_eq!(find_urls("Тут tg://resolve?domain=alice").len(), 1);
        // Bare `tg:` parses under parse_url policy but TDLib extraction
        // requires `tg://`, so the extractor does not claim it.
        assert!(parse_url("TG:resolve?domain=alice").is_some());
        assert!(find_urls("Тут TG:resolve?domain=alice").is_empty());
    }

    #[test]
    fn intense_probe_regressions() {
        // a+b@ keeps the full local part; dot before '+' restarts at '+'.
        assert_eq!(find("x a+b@c.com y")[0].value, "a+b@c.com");
        assert_eq!(find("x first+tag@c.com y")[0].value, "first+tag@c.com");
        // Second '@' kills the token entirely.
        assert!(find("a@b.com@alice").is_empty(), "{:?}", find("a@b.com@alice"));
        // Empty userinfo is not a bare URL.
        assert!(find("x @b.com y").iter().all(|f| f.kind != Kind::Url));
        // Bare IPv4 and ftp scheme extraction (TDLib protocol set).
        assert!(find_urls("see 127.0.0.1/path end").iter().any(|f| f.value == "127.0.0.1/path"));
        assert!(find_urls("see ftp://example.org/file end")
            .iter()
            .any(|f| f.value == "ftp://example.org/file"));
        // Bare hosts need a common TLD; unknown TLDs are not extracted.
        assert!(find_urls("see example.unknowntldzz end").is_empty());
        assert!(find_urls("see hello.world end").len() == 1);
        // Invalid port is dropped, URL ends at the host.
        let v = find_urls("see https://example.org:99999/ end");
        assert_eq!(v.len(), 1, "{v:?}");
        assert_eq!(v[0].value, "https://example.org");
        // Leading-dash label after '@' is still a URL in TDLib fix_url.
        assert!(find("x a@-b.com y").iter().any(|f| f.value == "a@-b.com"));
    }

    #[test]
    fn extracting_text_handles_punctuation() {
        let v = find("Привет @alice! https://example.org/a, #help@mychat /start@some_bot");
        assert!(v.iter().any(|f| f.value == "@alice"));
        assert!(v.iter().any(|f| f.value == "https://example.org/a"));
        assert!(v.iter().any(|f| f.value == "#help@mychat"));
        // Addressed command keeps its recipient (TDLib bot_command span).
        assert!(v.iter().any(|f| f.value == "/start@some_bot"), "{v:?}");
    }

    #[test]
    fn bracketed_ipv6_parses_but_is_not_extracted() {
        // TDLib find_entities does not detect bracket-literal URLs; the
        // corpus divergence is closed by matching extraction to TDLib
        // while parse_url remains the WHATWG authority.
        assert!(parse_url("http://[2001:db8::1]/path").is_some());
        assert!(find_urls("IPv6 http://[2001:db8::1]/path.").is_empty());
        assert!(find("Пишите @абвгде").iter().all(|v| v.kind != Kind::Mention));
        // TDLib's protocol scan accepts a scheme directly after other
        // protocol symbols; extraction starts at the scheme name.
        let v = find_urls("кhttp://example.org");
        assert_eq!(v.len(), 1, "{v:?}");
        assert_eq!(v[0].value, "http://example.org");
    }

    #[test]
    fn tdlib_matcher_rules() {
        let kinds =
            |text: &str| find(text).iter().map(|f| (f.kind, f.value.clone())).collect::<Vec<_>>();
        // Mention: 2..32 ASCII, short names 2..3 dropped except the
        // TDLib allowlist (gif/nft/pic/ufc/vid).
        assert!(kinds("@user").iter().any(|(_, v)| v == "@user"));
        assert!(kinds("@ab").is_empty(), "{:?}", kinds("@ab"));
        assert!(kinds("@gif").iter().any(|(_, v)| v == "@gif"));
        assert!(kinds("@abc").is_empty(), "{:?}", kinds("@abc"));
        // Bot command recipient must be 3..=32 or the command is dropped.
        assert!(kinds("/start@bo").is_empty(), "{:?}", kinds("/start@bo"));
        assert!(kinds("/start@bot").iter().any(|(_, v)| v == "/start@bot"));
        // Cashtag: uppercase tickers or 1INCH only.
        assert!(kinds("$USD").iter().any(|(_, v)| v == "$USD"));
        assert!(kinds("$1INCH").iter().any(|(_, v)| v == "$1INCH"));
        assert!(kinds("$1,000").iter().all(|(k, _)| *k != Kind::Cashtag), "{:?}", kinds("$1,000"));
        assert!(kinds("$usd").iter().all(|(k, _)| *k != Kind::Cashtag), "{:?}", kinds("$usd"));
        assert!(kinds("$TOOLONGTICKER").iter().all(|(k, _)| *k != Kind::Cashtag));
        // E-mail beats the bare-domain reading of the same token.
        let v = find("mail me at a@b.com #a");
        assert!(v.iter().any(|f| f.kind == Kind::Email && f.value == "a@b.com"), "{v:?}");
        let v = find("email first.last+tag@sub.example.co.uk end");
        assert_eq!(v.len(), 1, "{v:?}");
        assert_eq!(v[0].kind, Kind::Email);
        assert_eq!(v[0].value, "+tag@sub.example.co.uk");
        assert_eq!(utf16_len(&v[0].value), 22);
    }

    #[test]
    fn malformed_offsets_and_input_limits_never_panic() {
        let text = "😺https://example.org";
        for offset in 0..=text.encode_utf16().count() + 2 {
            for length in 0..=text.encode_utf16().count() + 2 {
                if let Some(range) = utf16_range(text, offset, length) {
                    assert!(text.is_char_boundary(range.start));
                    assert!(text.is_char_boundary(range.end));
                }
            }
        }
        let oversized = format!("{}https://example.org", "a".repeat(MAX_TEXT_BYTES));
        assert!(find_urls(&oversized).is_empty());
    }
}
