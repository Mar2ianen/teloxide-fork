//! Typed Telegram deep-link semantics.
//!
//! Rules follow pinned TDLib `LinkManager` (`td/telegram/LinkManager.cpp` /
//! `misc.cpp` at `f10611ee1f03f91ddae8185483a1ccfd3d664668`) and
//! <https://core.telegram.org/api/links>: fragment truncation, userinfo and
//! non-default port rejection, `t.me` subdomain normalization preserving
//! path/query, `/s/` preview-prefix stripping, configured `me_url_prefix`
//! hosts, and the `tg://` route table. See `SPEC.md` at the crate root for
//! the full policy and documented deviations (lane-2 TDLib helpers cannot
//! link standalone, so the typed-link lane is dispositioned, not executed).

use url::Url;

use crate::parse_url;

/// Prefix of render-side user-mention destinations (`tg://user?id=<id>`).
pub const TG_USER_MENTION_PREFIX: &str = "tg://user?id=";
/// Prefix of custom-emoji destinations (`tg://emoji?id=<id>`).
pub const TG_CUSTOM_EMOJI_PREFIX: &str = "tg://emoji?id=";
/// Prefix of formatted-date destinations (`tg://time?unix=<unix>...`).
pub const TG_TIME_PREFIX: &str = "tg://time?unix=";
/// Markdown link-destination middle for user mentions: `](tg://user?id=`.
pub const TG_USER_MENTION_MARKDOWN_SUFFIX: &str = "](tg://user?id=";
/// Markdown link-destination middle for custom emoji: `](tg://emoji?id=`.
pub const TG_CUSTOM_EMOJI_MARKDOWN_SUFFIX: &str = "](tg://emoji?id=";
/// HTML anchor prefix for user mentions: `<a href="tg://user?id=`.
pub const TG_USER_MENTION_HTML_PREFIX: &str = "<a href=\"tg://user?id=";

const STATIC_ALIASES: [&str; 3] = ["t.me", "telegram.me", "telegram.dog"];

// TDLib get_link_info disallowed_subdomains.
const DISALLOWED_SUBDOMAINS: [&str; 27] = [
    "addemoji",
    "addlist",
    "addstickers",
    "addstyle",
    "addtheme",
    "auction",
    "auth",
    "boost",
    "call",
    "confirmphone",
    "contact",
    "giftcode",
    "invoice",
    "joinchat",
    "login",
    "m",
    "nft",
    "proxy",
    "setlanguage",
    "share",
    "socks",
    "web",
    "webproxy",
    "a",
    "k",
    "z",
    "oauth",
];

const RESERVED_ROUTES: [&str; 10] = [
    "oauth",
    "login",
    "addstickers",
    "addemoji",
    "proxy",
    "socks",
    "iv",
    "boost",
    "invoice",
    "giftcode",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TelegramPeer {
    Username(String),
    ChatId(i64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BotStartKind {
    Start,
    StartGroup,
    StartChannel,
    StartApp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TelegramLink {
    Profile {
        username: String,
    },
    Message {
        peer: TelegramPeer,
        message_id: i32,
        /// Topic segment from `/<peer>/<topic>/<message>` or
        /// `/c/<id>/<topic>/<message>`.
        topic_id: Option<i32>,
        /// `comment=<id>` query context (discussion comment on a post).
        comment_id: Option<i32>,
        /// `thread=<id>` query context (thread starter message id).
        thread_id: Option<i32>,
    },
    /// The invite is intentionally not resolved to a chat ID.
    Invite {
        hash: String,
    },
    /// A numeric +... URL may mean a phone number, not an invite.
    AmbiguousPlus {
        value: String,
    },
    UserId(u64),
    /// Strict client-side `tg://emoji?id=<decimal u64>` candidate.
    /// This identifies a URL target only; the caller must validate its label
    /// and message entity before treating it as a custom-emoji occurrence.
    CustomEmojiFallback {
        id: u64,
    },
    BotStart {
        username: String,
        kind: BotStartKind,
        payload: String,
        app: Option<String>,
    },
    /// A story link: `tg://resolve?domain=<username>&story=<id>` or
    /// `https://t.me/<username>/s/<id>`.
    Story {
        username: String,
        story_id: i32,
    },
    Share {
        url: Option<String>,
    },
    /// OAuth, login, proxy etc.; do not send their query to third-party
    /// scanners.
    Reserved {
        route: String,
    },
    Other {
        route: String,
    },
}

/// Caller-supplied Telegram link namespace configuration.
///
/// The default namespace is the documented static aliases (`t.me`,
/// `telegram.me`, `telegram.dog`). A configured `me_url_prefix` host (from
/// `help.getConfig` in a full MTProto client) can be injected as an extra
/// host; parsing stays offline and deterministic, with no DNS or network
/// resolution. Invalid entries are dropped at construction.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TelegramLinkConfig {
    extra_hosts: Vec<String>,
}

impl TelegramLinkConfig {
    pub fn new(extra_hosts: impl IntoIterator<Item = impl Into<String>>) -> Self {
        let mut cfg = Self { extra_hosts: Vec::new() };
        for host in extra_hosts {
            cfg = cfg.with_extra_host(host);
        }
        cfg
    }

    pub fn with_extra_host(mut self, host: impl Into<String>) -> Self {
        if let Some(normalized) = normalize_config_host(&host.into()) {
            if !self.extra_hosts.contains(&normalized) {
                self.extra_hosts.push(normalized);
            }
        }
        self
    }

    #[must_use]
    pub fn extra_hosts(&self) -> &[String] {
        &self.extra_hosts
    }

    fn is_alias(&self, host: &str) -> bool {
        STATIC_ALIASES.contains(&host) || self.extra_hosts.iter().any(|h| h == host)
    }
}

fn normalize_config_host(raw: &str) -> Option<String> {
    let mut host = raw.trim().to_ascii_lowercase();
    for scheme in ["https://", "http://"] {
        if let Some(rest) = host.strip_prefix(scheme) {
            host = rest.to_string();
            break;
        }
    }
    let host = host.split('/').next().unwrap_or("");
    let host = host.strip_suffix('.').unwrap_or(host);
    let host = host.strip_prefix("www.").unwrap_or(host);
    if host.is_empty() || host.contains('@') || host.contains(':') || host.contains('[') {
        return None;
    }
    // Must be a plausible hostname under WHATWG parsing.
    let parsed = Url::parse(&format!("https://{host}")).ok()?;
    parsed.host_str().filter(|h| h.contains('.')).map(str::to_string)
}

/// TDLib `is_valid_username`: 1..=32 ASCII chars, first char a letter, all
/// alphanumeric or `_`, no trailing `_`, no `__`. This is the *link-domain*
/// validity (a parsed username need not be registrable today); account
/// creation rules such as the 5-char minimum are a separate policy.
pub fn is_valid_telegram_username(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.as_bytes()[0].is_ascii_alphabetic()
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !s.ends_with('_')
        && !s.contains("__")
}

/// Bot API start-parameter shape: 1..=64 base64url chars. Builders enforce
/// this; the parser is lenient and preserves payloads it cannot rebuild.
pub fn is_valid_start_parameter(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn is_valid_web_app_name(s: &str) -> bool {
    s.len() >= 3 && is_valid_telegram_username(s)
}

fn is_token(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 256
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn parse_positive_message_id(s: &str) -> Option<i32> {
    s.parse::<i32>().ok().filter(|n| *n > 0)
}

fn positive_opt(v: Option<i32>) -> Option<i32> {
    v.filter(|n| *n > 0)
}

/// Strictly recognize Telegram domains and `tg:` URIs with the default
/// static-alias namespace. Does not perform network resolution of names,
/// users, channels, or invites.
pub fn parse_telegram_link(raw: &str) -> Option<TelegramLink> {
    parse_telegram_link_with_config(raw, &TelegramLinkConfig::default())
}

/// Like [`parse_telegram_link`], with an explicitly injected namespace
/// configuration (configured `me_url_prefix` hosts).
pub fn parse_telegram_link_with_config(
    raw: &str,
    config: &TelegramLinkConfig,
) -> Option<TelegramLink> {
    let trimmed = raw.trim();
    // The strict emoji shortcut must honor the same size limit as parse_url.
    if trimmed.len() > crate::MAX_URL_BYTES {
        return None;
    }
    if let Some(id) = parse_custom_emoji_uri(trimmed) {
        return Some(TelegramLink::CustomEmojiFallback { id });
    }
    // Fragment is not part of the route (TDLib truncates at '#'): retry
    // the strict spelling on the fragment-stripped input so that
    // normalization stays idempotent (cargo-fuzz: `tg://emoji?id=09#x`).
    let stripped = trimmed.split('#').next().unwrap_or("");
    if stripped.len() != trimmed.len() {
        if let Some(id) = parse_custom_emoji_uri(stripped) {
            return Some(TelegramLink::CustomEmojiFallback { id });
        }
    }
    let url = parse_url(raw)?;
    if url.scheme() == "tg" {
        return Some(parse_tg(&url));
    }
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    // TDLib get_link_info: userinfo and non-default ports are external.
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    if matches!(url.port(), Some(port) if !matches!(port, 80 | 443)) {
        return None;
    }
    let host_raw = url.host_str()?;
    let host = host_raw.strip_suffix('.').unwrap_or(host_raw).to_ascii_lowercase();

    // Username subdomain of t.me: normalize to path form while preserving
    // the entire remaining path and query (TDLib get_link_info). The
    // conventional `www.t.me` spelling is an alias, not a username
    // subdomain (documented deviation from TDLib's subdomain-first quirk).
    if host != "www.t.me" {
        if let Some(name) = host.strip_suffix(".t.me").filter(|name| !name.contains('.')) {
            let name_lower = name.to_ascii_lowercase();
            if !is_valid_telegram_username(&name_lower)
                || DISALLOWED_SUBDOMAINS.contains(&name_lower.as_str())
            {
                return None;
            }
            let mut segments = vec![name_lower];
            segments.extend(path_segments(&url));
            return Some(parse_tme_segments(&segments, &url));
        }
    }

    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    if !config.is_alias(&host) {
        return None;
    }
    let mut segments = path_segments(&url);
    // Strip `/s/` preview prefixes (public preview links), repeatedly.
    while segments.len() >= 2 && segments[0].eq_ignore_ascii_case("s") {
        segments.remove(0);
    }
    Some(parse_tme_segments(&segments, &url))
}

fn parse_tme_segments(segments: &[String], url: &Url) -> TelegramLink {
    let joined = segments.join("/");
    let Some(first) = segments.first() else {
        return TelegramLink::Other { route: String::new() };
    };
    let first_lower = first.to_ascii_lowercase();
    let comment_id = get_query(url, "comment").and_then(|s| parse_positive_message_id(&s));
    let thread_id = get_query(url, "thread").and_then(|s| parse_positive_message_id(&s));

    if first.starts_with('+') && first.len() > 1 && segments.len() == 1 {
        let token = &first[1..];
        if !is_token(token) {
            return TelegramLink::Other { route: "invalid_plus".into() };
        }
        return if token.bytes().all(|b| b.is_ascii_digit()) {
            TelegramLink::AmbiguousPlus { value: token.into() }
        } else {
            TelegramLink::Invite { hash: token.into() }
        };
    }
    if first_lower == "joinchat" {
        if segments.len() == 2 && segments.get(1).is_some_and(|h| is_token(h)) {
            return TelegramLink::Invite { hash: segments[1].clone() };
        }
        return TelegramLink::Other { route: joined };
    }
    if first_lower == "c" {
        if let Some(link) = parse_private_message(segments, comment_id, thread_id) {
            return link;
        }
        return TelegramLink::Other { route: joined };
    }
    if first_lower == "share" && segments.get(1).is_some_and(|s| s.eq_ignore_ascii_case("url")) {
        return TelegramLink::Share { url: get_query(url, "url") };
    }
    // Telegram also documents /share?url=… and the legacy /msg/url.
    // Require an actual target and preserve existing bot-start links for
    // these overlapping profile and direct Mini App spellings.
    let share_alias = match segments {
        [_] => first_lower == "share",
        [_, second] => first_lower == "msg" && second.eq_ignore_ascii_case("url"),
        _ => false,
    };
    if share_alias {
        if let Some(target) = get_query(url, "url").filter(|target| !target.is_empty()) {
            if start_param(url).is_none() {
                return TelegramLink::Share { url: Some(target) };
            }
        }
    }
    if RESERVED_ROUTES.contains(&first_lower.as_str()) {
        return if segments.len() == 1 {
            TelegramLink::Reserved { route: first_lower }
        } else {
            TelegramLink::Other { route: joined }
        };
    }
    if !is_valid_telegram_username(first) {
        return TelegramLink::Other { route: joined };
    }
    let username = first_lower;

    // /<username>/s/<story_id>
    if segments.len() == 3
        && segments[1].eq_ignore_ascii_case("s")
        && parse_positive_message_id(&segments[2]).is_some()
    {
        let story_id = parse_positive_message_id(&segments[2]).unwrap();
        return TelegramLink::Story { username, story_id };
    }

    if let Some((kind, payload)) = start_param(url) {
        let app = if kind == BotStartKind::StartApp {
            web_app_from(segments.get(1))
                .or_else(|| get_query(url, "appname").filter(|a| is_valid_web_app_name(a)))
        } else {
            None
        };
        return TelegramLink::BotStart { username, kind, payload, app };
    }
    // /<username>/<web_app_name> (direct Mini App link, no startapp query)
    if segments.len() == 2 && is_valid_web_app_name(&segments[1]) {
        return TelegramLink::BotStart {
            username,
            kind: BotStartKind::StartApp,
            payload: String::new(),
            app: Some(segments[1].clone()),
        };
    }

    if let Some(second) = segments.get(1) {
        if segments.len() == 2 && parse_positive_message_id(second).is_some() {
            let message_id = parse_positive_message_id(second).unwrap();
            return TelegramLink::Message {
                peer: TelegramPeer::Username(username),
                message_id,
                topic_id: None,
                comment_id,
                thread_id,
            };
        }
        if segments.len() == 3
            && parse_positive_message_id(second).is_some()
            && parse_positive_message_id(&segments[2]).is_some()
        {
            let topic_id = parse_positive_message_id(second).unwrap();
            let message_id = parse_positive_message_id(&segments[2]).unwrap();
            return TelegramLink::Message {
                peer: TelegramPeer::Username(username),
                message_id,
                topic_id: Some(topic_id),
                comment_id,
                thread_id,
            };
        }
        return TelegramLink::Other { route: joined };
    }
    TelegramLink::Profile { username }
}

fn web_app_from(seg: Option<&String>) -> Option<String> {
    seg.filter(|s| is_valid_web_app_name(s)).cloned()
}

fn parse_private_message(
    segments: &[String],
    comment_id: Option<i32>,
    thread_id: Option<i32>,
) -> Option<TelegramLink> {
    let local: i64 = segments.get(1)?.parse().ok()?;
    if !(1..1_000_000_000_000).contains(&local) {
        return None;
    }
    // t.me/c/123... is a channel/supergroup ID without the Bot API -100 prefix.
    let chat_id = (-1_000_000_000_000_i64).checked_sub(local)?;
    let (topic_id, message_id) = match segments {
        [_, _, message] => (None, parse_positive_message_id(message)?),
        [_, _, topic, message] => {
            (Some(parse_positive_message_id(topic)?), parse_positive_message_id(message)?)
        }
        _ => return None,
    };
    Some(TelegramLink::Message {
        peer: TelegramPeer::ChatId(chat_id),
        message_id,
        topic_id,
        comment_id,
        thread_id,
    })
}

fn parse_tg(url: &Url) -> TelegramLink {
    let path = url.host_str().unwrap_or_else(|| url.path().trim_matches('/'));
    let name = path.to_ascii_lowercase();
    let comment_id = get_query(url, "comment").and_then(|s| parse_positive_message_id(&s));
    let thread_id = get_query(url, "thread").and_then(|s| parse_positive_message_id(&s));
    match name.as_str() {
        "user" => get_query(url, "id")
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|id| *id > 0)
            .map_or(TelegramLink::Other { route: name }, TelegramLink::UserId),
        "resolve" => {
            let username = get_query(url, "domain").filter(|s| is_valid_telegram_username(s));
            match username {
                Some(username) => {
                    let username = username.to_ascii_lowercase();
                    if let Some(story_id) =
                        get_query(url, "story").and_then(|s| parse_positive_message_id(&s))
                    {
                        return TelegramLink::Story { username, story_id };
                    }
                    if let Some((kind, payload)) = start_param(url) {
                        let app = if kind == BotStartKind::StartApp {
                            get_query(url, "appname").filter(|a| is_valid_web_app_name(a))
                        } else {
                            None
                        };
                        return TelegramLink::BotStart { username, kind, payload, app };
                    }
                    if let Some(message_id) =
                        get_query(url, "post").and_then(|s| parse_positive_message_id(&s))
                    {
                        return TelegramLink::Message {
                            peer: TelegramPeer::Username(username),
                            message_id,
                            topic_id: None,
                            comment_id,
                            thread_id,
                        };
                    }
                    TelegramLink::Profile { username }
                }
                None => TelegramLink::Other { route: "resolve".into() },
            }
        }
        "join" => get_query(url, "invite")
            .filter(|s| is_token(s))
            .map_or(TelegramLink::Other { route: name }, |hash| TelegramLink::Invite { hash }),
        "msg_url" | "share" => TelegramLink::Share { url: get_query(url, "url") },
        "privatepost" => parse_privatepost(url, comment_id, thread_id)
            .unwrap_or(TelegramLink::Other { route: name }),
        "openmessage" => parse_openmessage(url, comment_id, thread_id)
            .unwrap_or(TelegramLink::Other { route: name }),
        "login" | "proxy" | "socks" | "confirmphone" | "passport" => {
            TelegramLink::Reserved { route: name }
        }
        _ => TelegramLink::Other { route: name },
    }
}

fn chat_id_from_privatepost_channel(v: i64) -> Option<i64> {
    if (1..1_000_000_000_000).contains(&v) {
        // Bare channel id (as in t.me/c/<bare>/...).
        (-1_000_000_000_000_i64).checked_sub(v)
    } else if (-1_999_999_999_999..-1_000_000_000_000).contains(&v) {
        // Already a Bot API -100... channel id.
        Some(v)
    } else {
        None
    }
}

fn parse_privatepost(
    url: &Url,
    comment_id: Option<i32>,
    thread_id: Option<i32>,
) -> Option<TelegramLink> {
    // tg://privatepost?channel=<bare-or-botapi-id>&post=<id>[&thread=][&comment=]
    let channel: i64 = get_query(url, "channel")?.parse().ok()?;
    let chat_id = chat_id_from_privatepost_channel(channel)?;
    let message_id = get_query(url, "post").and_then(|s| parse_positive_message_id(&s))?;
    Some(TelegramLink::Message {
        peer: TelegramPeer::ChatId(chat_id),
        message_id,
        topic_id: None,
        comment_id,
        thread_id,
    })
}

fn parse_openmessage(
    url: &Url,
    comment_id: Option<i32>,
    thread_id: Option<i32>,
) -> Option<TelegramLink> {
    // tg://openmessage?chat_id=<id>&message_id=<id> (or user_id=<id> for DMs)
    let message_id = get_query(url, "message_id").and_then(|s| parse_positive_message_id(&s))?;
    let chat_id = match get_query(url, "chat_id").and_then(|s| s.parse::<i64>().ok()) {
        Some(v) if v != 0 => v,
        _ => {
            let user_id: i64 = get_query(url, "user_id")?.parse().ok()?;
            if user_id <= 0 {
                return None;
            }
            user_id
        }
    };
    Some(TelegramLink::Message {
        peer: TelegramPeer::ChatId(chat_id),
        message_id,
        topic_id: None,
        comment_id,
        thread_id,
    })
}

/// Deterministic start-parameter selection: when several of
/// `start`/`startgroup`/`startchannel`/`startapp` are present, precedence is
/// startgroup > startchannel > startapp > start, independent of query order
/// (documented deviation from TDLib's first-match loop; same-key duplicates
/// take the first value). A bare key (`?startapp`) yields an empty payload.
fn start_param(url: &Url) -> Option<(BotStartKind, String)> {
    let mut found: [Option<String>; 4] = [None, None, None, None];
    for (key, value) in url.query_pairs() {
        let slot = match key.as_ref() {
            "start" => Some(3),
            "startgroup" => Some(0),
            "startchannel" => Some(1),
            "startapp" => Some(2),
            _ => None,
        };
        if slot.is_some_and(|slot| found[slot].is_none()) {
            found[slot.unwrap()] = Some(value.into_owned());
        }
    }
    let kinds = [
        BotStartKind::StartGroup,
        BotStartKind::StartChannel,
        BotStartKind::StartApp,
        BotStartKind::Start,
    ];
    for (kind, value) in kinds.into_iter().zip(found) {
        if let Some(payload) = value {
            return Some((kind, payload));
        }
    }
    None
}

fn get_query(url: &Url, name: &str) -> Option<String> {
    url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned())
}

fn percent_decode(segment: &str) -> String {
    let bytes = segment.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && (bytes[i + 1] as char).is_ascii_hexdigit()
            && (bytes[i + 2] as char).is_ascii_hexdigit()
        {
            let hi = (bytes[i + 1] as char).to_digit(16).unwrap();
            let lo = (bytes[i + 2] as char).to_digit(16).unwrap();
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn path_segments(url: &Url) -> Vec<String> {
    url.path().split('/').filter(|s| !s.is_empty()).take(8).map(percent_decode).collect()
}

/// Parse the exact URI spelling used by the documented client compatibility
/// format. Does not parse or normalize a URL and never performs network I/O.
/// The 20-digit cap is a deliberate bound (valid u64 decimal strings fit).
pub fn parse_custom_emoji_uri(raw: &str) -> Option<u64> {
    let digits = raw.strip_prefix("tg://emoji?id=")?;
    if digits.is_empty() || digits.len() > 20 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u64>().ok().filter(|id| *id > 0)
}

// ---------------------------------------------------------------------------
// Builders. Every builder validates its inputs and returns `None` instead of
// fabricating a URL for non-representable values. Round-trip invariant:
// `parse_telegram_link(build(x).as_str()) == Some(x)` for representable x
// (see SPEC.md for the documented exceptions).
// ---------------------------------------------------------------------------

/// Percent-encode a query value (form encoding: space becomes `+`).
pub fn escape_query_value(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}

/// Percent-encode one path segment (unreserved bytes pass through).
pub fn escape_path_segment(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for &b in value.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn build_url(base: &str, query: &[(&str, &str)]) -> Option<Url> {
    let mut url = Url::parse(base).ok()?;
    if !query.is_empty() {
        url.query_pairs_mut().clear().extend_pairs(query.iter().copied());
    }
    Some(url)
}

fn append_context(url: &mut Url, comment_id: Option<i32>, thread_id: Option<i32>) {
    let mut pairs: Vec<(String, String)> = Vec::new();
    if let Some(c) = positive_opt(comment_id) {
        pairs.push(("comment".into(), c.to_string()));
    }
    if let Some(t) = positive_opt(thread_id) {
        pairs.push(("thread".into(), t.to_string()));
    }
    if !pairs.is_empty() {
        url.query_pairs_mut()
            .clear()
            .extend_pairs(pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    }
}

// These first path segments are always dispatched as routes before username
// classification, unlike a domain parameter in a tg://resolve link.
fn is_tme_path_username(username: &str) -> bool {
    is_valid_telegram_username(username)
        && !["c", "joinchat"]
            .iter()
            .chain(RESERVED_ROUTES.iter())
            .any(|route| username.eq_ignore_ascii_case(route))
}

fn context_valid(comment_id: Option<i32>, thread_id: Option<i32>) -> bool {
    comment_id.is_none_or(|v| v > 0) && thread_id.is_none_or(|v| v > 0)
}

/// `https://t.me/<username>` (username case preserved; parsing
/// canonicalizes usernames to lowercase)
pub fn profile_url(username: &str) -> Option<Url> {
    if !is_tme_path_username(username) {
        return None;
    }
    Url::parse(&format!("https://t.me/{}", escape_path_segment(username))).ok()
}

/// `tg://user/?id=<id>` — the spelling historically produced by
/// `teloxide-core`'s `UserId::url`.
pub fn user_id_url(id: u64) -> Option<Url> {
    if id == 0 {
        return None;
    }
    Url::parse(&format!("tg://user/?id={id}")).ok()
}

/// `tg://user?id=<id>` — the spelling produced by renderers.
pub fn user_mention_url(id: u64) -> Option<Url> {
    if id == 0 {
        return None;
    }
    Url::parse(&format!("{TG_USER_MENTION_PREFIX}{id}")).ok()
}

/// `tg://emoji?id=<id>`
pub fn custom_emoji_url(id: u64) -> Option<Url> {
    if id == 0 {
        return None;
    }
    Url::parse(&format!("{TG_CUSTOM_EMOJI_PREFIX}{id}")).ok()
}

/// `tg://time?unix=<unix>&format=<format>`
pub fn time_url(unix: i64, format: &str) -> Option<Url> {
    if unix <= 0 || format.is_empty() || format.len() > 128 {
        return None;
    }
    build_url("tg://time", &[("unix", &unix.to_string()), ("format", format)])
}

/// `https://t.me/<username>[/<topic>]/<message>[?comment=&thread=]`
pub fn message_url_username(
    username: &str,
    message_id: i32,
    topic_id: Option<i32>,
    comment_id: Option<i32>,
    thread_id: Option<i32>,
) -> Option<Url> {
    // A username of exactly "s" is not representable in path form: the
    // parser strips a leading `/s/` preview segment (TDLib parity), so
    // `t.me/s/<id>` would re-parse as a preview link, not this message.
    // (Found by cargo-fuzz: normalize_telegram_url("S.t.me/S79").)
    if username.eq_ignore_ascii_case("s") {
        return None;
    }
    if !is_tme_path_username(username)
        || message_id <= 0
        || !positive_opt(topic_id).map_or(topic_id.is_none(), |_| true)
        || topic_id.is_some_and(|v| v <= 0)
        || !context_valid(comment_id, thread_id)
    {
        return None;
    }
    let user = escape_path_segment(username);
    let base = match topic_id {
        Some(topic) => format!("https://t.me/{user}/{topic}/{message_id}"),
        None => format!("https://t.me/{user}/{message_id}"),
    };
    let mut url = Url::parse(&base).ok()?;
    append_context(&mut url, comment_id, thread_id);
    Some(url)
}

/// `https://t.me/c/<bare_chat_id>[/<topic>]/<message>[?comment=&thread=]`
/// where `bare_chat_id` is the positive id without the Bot API `-100` prefix.
pub fn private_message_url(
    bare_chat_id: i64,
    message_id: i32,
    topic_id: Option<i32>,
    comment_id: Option<i32>,
    thread_id: Option<i32>,
) -> Option<Url> {
    if !(1..1_000_000_000_000).contains(&bare_chat_id)
        || message_id <= 0
        || topic_id.is_some_and(|v| v <= 0)
        || !context_valid(comment_id, thread_id)
    {
        return None;
    }
    let base = match topic_id {
        Some(topic) => format!("https://t.me/c/{bare_chat_id}/{topic}/{message_id}"),
        None => format!("https://t.me/c/{bare_chat_id}/{message_id}"),
    };
    let mut url = Url::parse(&base).ok()?;
    append_context(&mut url, comment_id, thread_id);
    Some(url)
}

/// Bot deep link. `Start` requires a valid non-empty payload; `StartGroup`
/// and `StartChannel` accept an empty payload; `StartApp` takes a validated
/// web-app name in `app` (path form) or a valid payload (query form).
pub fn bot_start_url(
    username: &str,
    kind: &BotStartKind,
    payload: &str,
    app: Option<&str>,
) -> Option<Url> {
    if !is_tme_path_username(username) {
        return None;
    }
    if !payload.is_empty() && !is_valid_start_parameter(payload) {
        return None;
    }
    let user = escape_path_segment(username);
    match kind {
        BotStartKind::Start => {
            if app.is_some() || !is_valid_start_parameter(payload) {
                return None;
            }
            build_url(&format!("https://t.me/{user}"), &[("start", payload)])
        }
        BotStartKind::StartGroup => {
            if app.is_some() {
                return None;
            }
            let base = format!("https://t.me/{user}");
            if payload.is_empty() {
                build_url(&base, &[("startgroup", "")])
            } else {
                build_url(&base, &[("startgroup", payload)])
            }
        }
        BotStartKind::StartChannel => {
            if app.is_some() {
                return None;
            }
            build_url(&format!("https://t.me/{user}"), &[("startchannel", payload)])
        }
        BotStartKind::StartApp => match app {
            Some(app_name) => {
                // Direct-app path form `/s/<app>` collides with the `/s/`
                // preview prefix the parser strips; not representable.
                // The legacy share route also wins over a direct Mini App
                // for this exact username/app combination.
                if username.eq_ignore_ascii_case("s")
                    || (username.eq_ignore_ascii_case("share")
                        && app_name.eq_ignore_ascii_case("url"))
                    || !is_valid_web_app_name(app_name)
                {
                    return None;
                }
                let base = format!("https://t.me/{user}/{}", escape_path_segment(app_name));
                if payload.is_empty() {
                    Url::parse(&base).ok()
                } else {
                    build_url(&base, &[("startapp", payload)])
                }
            }
            None => {
                if !is_valid_start_parameter(payload) {
                    return None;
                }
                build_url(&format!("https://t.me/{user}"), &[("startapp", payload)])
            }
        },
    }
}

/// `https://t.me/+<hash>` (all-digit hashes are ambiguous with phone
/// numbers and are not representable as invites).
pub fn invite_url(hash: &str) -> Option<Url> {
    if !is_token(hash) || hash.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Url::parse(&format!("https://t.me/+{}", escape_path_segment(hash))).ok()
}

/// `https://t.me/joinchat/<hash>`
pub fn joinchat_url(hash: &str) -> Option<Url> {
    if !is_token(hash) {
        return None;
    }
    Url::parse(&format!("https://t.me/joinchat/{}", escape_path_segment(hash))).ok()
}

/// `tg://resolve?domain=<username>&post=<id>[&thread=][&comment=]`
pub fn resolve_post_url(
    username: &str,
    post_id: i32,
    thread_id: Option<i32>,
    comment_id: Option<i32>,
) -> Option<Url> {
    if !is_valid_telegram_username(username)
        || post_id <= 0
        || !context_valid(comment_id, thread_id)
    {
        return None;
    }
    let mut pairs: Vec<(String, String)> =
        vec![("domain".into(), username.to_string()), ("post".into(), post_id.to_string())];
    if let Some(t) = positive_opt(thread_id) {
        pairs.push(("thread".into(), t.to_string()));
    }
    if let Some(c) = positive_opt(comment_id) {
        pairs.push(("comment".into(), c.to_string()));
    }
    let mut url = Url::parse("tg://resolve").ok()?;
    url.query_pairs_mut().clear().extend_pairs(pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    Some(url)
}

/// `tg://privatepost?channel=<bare>&post=<id>[&thread=][&comment=]`
pub fn privatepost_url(
    bare_channel_id: i64,
    post_id: i32,
    thread_id: Option<i32>,
    comment_id: Option<i32>,
) -> Option<Url> {
    if !(1..1_000_000_000_000).contains(&bare_channel_id)
        || post_id <= 0
        || !context_valid(comment_id, thread_id)
    {
        return None;
    }
    let mut pairs: Vec<(String, String)> =
        vec![("channel".into(), bare_channel_id.to_string()), ("post".into(), post_id.to_string())];
    if let Some(t) = positive_opt(thread_id) {
        pairs.push(("thread".into(), t.to_string()));
    }
    if let Some(c) = positive_opt(comment_id) {
        pairs.push(("comment".into(), c.to_string()));
    }
    let mut url = Url::parse("tg://privatepost").ok()?;
    url.query_pairs_mut().clear().extend_pairs(pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    Some(url)
}

/// `tg://resolve?domain=<username>&story=<id>`
pub fn story_url(username: &str, story_id: i32) -> Option<Url> {
    if !is_valid_telegram_username(username) || story_id <= 0 {
        return None;
    }
    build_url("tg://resolve", &[("domain", username), ("story", &story_id.to_string())])
}

/// `https://t.me/share/url?url=<percent-encoded>`
pub fn share_url(raw_url: &str) -> Option<Url> {
    if raw_url.is_empty() || raw_url.len() > crate::MAX_URL_BYTES {
        return None;
    }
    build_url("https://t.me/share/url", &[("url", raw_url)])
        .filter(|url| url.as_str().len() <= crate::MAX_URL_BYTES)
}

/// Canonicalize a Telegram link: WHATWG-normalize first (scheme/host
/// lowercasing, fragment removal), then parse and rebuild the canonical
/// spelling for representable routes. Normalizing first is what makes the
/// operation idempotent even when the raw spelling (e.g. `tG://emoji?id=09#x`)
/// classifies differently from its normalized form. `Reserved`/`Other`
/// routes and non-representable values (e.g. payloads outside the builder
/// charset, DM `openmessage` peers without a `t.me` form) fall back to the
/// WHATWG-normalized spelling.
pub fn normalize_telegram_url(raw: &str) -> Option<String> {
    let normalized = crate::normalize_url(raw)?.to_string();
    let link = parse_telegram_link(&normalized)?;
    let rebuilt = match &link {
        TelegramLink::Profile { username } => profile_url(username),
        TelegramLink::Message { peer, message_id, topic_id, comment_id, thread_id } => match peer {
            TelegramPeer::Username(username) => {
                message_url_username(username, *message_id, *topic_id, *comment_id, *thread_id)
            }
            TelegramPeer::ChatId(chat_id) => {
                let bare = (-1_000_000_000_000_i64).checked_sub(*chat_id).filter(|b| *b > 0);
                bare.and_then(|b| {
                    private_message_url(b, *message_id, *topic_id, *comment_id, *thread_id)
                })
            }
        },
        TelegramLink::Invite { hash } => invite_url(hash).or_else(|| joinchat_url(hash)),
        TelegramLink::AmbiguousPlus { value } => Url::parse(&format!("https://t.me/+{value}")).ok(),
        TelegramLink::UserId(id) => user_id_url(*id),
        TelegramLink::CustomEmojiFallback { id } => custom_emoji_url(*id),
        TelegramLink::BotStart { username, kind, payload, app } => {
            bot_start_url(username, kind, payload, app.as_deref())
        }
        TelegramLink::Story { username, story_id } => story_url(username, *story_id),
        TelegramLink::Share { url: Some(u) } => share_url(u),
        TelegramLink::Share { url: None } => Url::parse("https://t.me/share/url").ok(),
        TelegramLink::Reserved { .. } | TelegramLink::Other { .. } => None,
    };
    if let Some(url) = rebuilt {
        return Some(url.to_string());
    }
    Some(normalized)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_chat_ids_are_only_calculated_from_c_routes() {
        assert_eq!(
            parse_telegram_link("t.me/c/123456/789"),
            Some(TelegramLink::Message {
                peer: TelegramPeer::ChatId(-1_000_000_123_456),
                message_id: 789,
                topic_id: None,
                comment_id: None,
                thread_id: None,
            })
        );
        assert!(matches!(
            parse_telegram_link("https://t.me/c/123456/321/789"),
            Some(TelegramLink::Message { topic_id: Some(321), .. })
        ));
    }

    #[test]
    fn spoofed_host_cannot_become_telegram() {
        assert!(parse_telegram_link("https://t.me.evil.example/alice").is_none());
        assert!(parse_telegram_link("https://t.me@evil.example/alice").is_none());
        assert!(parse_telegram_link("https://evil.example@t.me/alice").is_none());
        assert!(parse_telegram_link("https://t.me:8443/alice").is_none());
    }

    #[test]
    fn no_fake_id_for_username() {
        assert_eq!(
            parse_telegram_link("t.me/alice"),
            Some(TelegramLink::Profile { username: "alice".into() })
        );
        assert!(matches!(parse_telegram_link("tg://user?id=42"), Some(TelegramLink::UserId(42))));
        assert!(matches!(parse_telegram_link("tg://user/?id=42"), Some(TelegramLink::UserId(42))));
    }

    #[test]
    fn custom_emoji_uri_parser_is_strict_and_canonicalizes_decimal_ids() {
        assert_eq!(parse_custom_emoji_uri("tg://emoji?id=42"), Some(42));
        assert_eq!(parse_custom_emoji_uri("tg://emoji?id=00042"), Some(42));
        assert_eq!(parse_custom_emoji_uri("tg://emoji?id=18446744073709551615"), Some(u64::MAX));
        for invalid in [
            "tg://emoji?id=",
            "tg://emoji?id=0",
            "tg://emoji?id=18446744073709551616",
            "tg://emoji?id=000000000000000000042",
            "tg://emoji?id=٤٢",
            "tg://emoji?id=%34%32",
            "tg://emoji?id=42&x=1",
            "tg://emoji?id=42?id=1",
            "tg://emoji?id=42#fragment",
            "tg://emoji/42?id=42",
            "tg://user@emoji?id=42",
            "tg://emoji.evil.example?id=42",
            "TG://emoji?id=42",
            " tg://emoji?id=42",
        ] {
            assert_eq!(parse_custom_emoji_uri(invalid), None, "{invalid}");
        }
        assert_eq!(
            parse_telegram_link("tg://emoji?id=00042"),
            Some(TelegramLink::CustomEmojiFallback { id: 42 })
        );
    }

    #[test]
    fn hidden_secrets_are_not_unwrapped_into_external_urls() {
        assert!(matches!(
            parse_telegram_link("tg://login?token=SYNTHETIC"),
            Some(TelegramLink::Reserved { .. })
        ));
        assert!(matches!(
            parse_telegram_link("t.me/+79991234567"),
            Some(TelegramLink::AmbiguousPlus { .. })
        ));
        assert!(matches!(
            parse_telegram_link("t.me/+12345"),
            Some(TelegramLink::AmbiguousPlus { .. })
        ));
    }

    #[test]
    fn schemeless_telegram_share_preserves_embedded_target_scheme() {
        let target = "https://example.org/a";
        let expected = TelegramLink::Share { url: Some(target.to_owned()) };
        let canonical = share_url(target).unwrap().to_string();

        for raw in [
            "t.me/share/url?url=https://example.org/a",
            "telegram.me/share?url=https://example.org/a",
            "t.me/msg/url?url=https://example.org/a",
            "t.me:443/share/url?url=https://example.org/a#note",
            "https://t.me/share/url?url=https://example.org/a",
            "tg://msg_url?url=https://example.org/a",
        ] {
            assert_eq!(parse_telegram_link(raw).as_ref(), Some(&expected), "{raw}");
            assert_eq!(normalize_telegram_url(raw).as_deref(), Some(canonical.as_str()), "{raw}");
        }

        let config = TelegramLinkConfig::new(["links.example"]);
        let raw = "links.example/share/url?url=https://example.org/a";
        assert_eq!(parse_telegram_link_with_config(raw, &config), Some(expected));
        assert_eq!(parse_telegram_link(raw), None);
    }

    #[test]
    fn bot_deep_link_and_share() {
        assert_eq!(
            parse_telegram_link("t.me/some_bot/app?startapp=abc"),
            Some(TelegramLink::BotStart {
                username: "some_bot".into(),
                kind: BotStartKind::StartApp,
                payload: "abc".into(),
                app: Some("app".into()),
            })
        );
        assert!(matches!(
            parse_telegram_link("t.me/share/url?url=https%3A%2F%2Fexample.org"),
            Some(TelegramLink::Share { .. })
        ));
    }

    #[test]
    fn subdomain_preserves_full_context() {
        // The starter subdomain branch discarded query/route context.
        assert_eq!(
            parse_telegram_link("https://alice.t.me/123?comment=7&thread=9"),
            Some(TelegramLink::Message {
                peer: TelegramPeer::Username("alice".into()),
                message_id: 123,
                topic_id: None,
                comment_id: Some(7),
                thread_id: Some(9),
            })
        );
        assert!(matches!(
            parse_telegram_link("https://alice.t.me?start=x"),
            Some(TelegramLink::BotStart { .. })
        ));
        assert!(matches!(
            parse_telegram_link("https://alice.t.me/321/123"),
            Some(TelegramLink::Message { topic_id: Some(321), .. })
        ));
        // Disallowed subdomains are not profiles.
        assert!(parse_telegram_link("https://login.t.me/foo").is_none());
        assert!(parse_telegram_link("https://share.t.me/foo").is_none());
    }

    #[test]
    fn comment_thread_and_privatepost_and_openmessage() {
        assert!(matches!(
            parse_telegram_link("https://t.me/example_channel/42?comment=17"),
            Some(TelegramLink::Message { comment_id: Some(17), thread_id: None, .. })
        ));
        assert!(matches!(
            parse_telegram_link("https://t.me/example_channel/42?thread=1"),
            Some(TelegramLink::Message { thread_id: Some(1), .. })
        ));
        assert_eq!(
            parse_telegram_link("tg://privatepost?channel=1932061163&post=42&comment=7"),
            Some(TelegramLink::Message {
                peer: TelegramPeer::ChatId(-1_001_932_061_163),
                message_id: 42,
                topic_id: None,
                comment_id: Some(7),
                thread_id: None,
            })
        );
        assert!(matches!(
            parse_telegram_link("tg://openmessage?user_id=777&message_id=5"),
            Some(TelegramLink::Message { peer: TelegramPeer::ChatId(777), message_id: 5, .. })
        ));
        assert!(matches!(
            parse_telegram_link("tg://resolve?domain=durov&post=42&thread=3"),
            Some(TelegramLink::Message { thread_id: Some(3), .. })
        ));
    }

    #[test]
    fn story_and_appname_and_start_precedence() {
        assert_eq!(
            parse_telegram_link("tg://resolve?domain=gnome_ru&story=420"),
            Some(TelegramLink::Story { username: "gnome_ru".into(), story_id: 420 })
        );
        assert!(matches!(
            parse_telegram_link("https://t.me/gnome_ru/s/420"),
            Some(TelegramLink::Story { story_id: 420, .. })
        ));
        assert_eq!(
            parse_telegram_link("tg://resolve?domain=some_bot&startapp=pay&appname=shopapp"),
            Some(TelegramLink::BotStart {
                username: "some_bot".into(),
                kind: BotStartKind::StartApp,
                payload: "pay".into(),
                app: Some("shopapp".into()),
            })
        );
        // Conflicting start params: deterministic precedence regardless of order.
        let a = parse_telegram_link("https://t.me/some_bot?start=x&startgroup=y");
        let b = parse_telegram_link("https://t.me/some_bot?startgroup=y&start=x");
        assert_eq!(a, b);
        assert!(matches!(a, Some(TelegramLink::BotStart { kind: BotStartKind::StartGroup, .. })));
    }

    #[test]
    fn configured_alias_preview_prefix_and_encoding() {
        let cfg = TelegramLinkConfig::new(["https://clean.example/"]);
        assert!(matches!(
            parse_telegram_link_with_config("https://clean.example/alice/1", &cfg),
            Some(TelegramLink::Message { .. })
        ));
        assert!(parse_telegram_link("https://clean.example/alice/1").is_none());
        // /s/ preview prefix
        assert!(matches!(
            parse_telegram_link("https://t.me/s/alice/123"),
            Some(TelegramLink::Message { message_id: 123, .. })
        ));
        // Percent-encoded username segment decodes once.
        assert_eq!(
            parse_telegram_link("https://t.me/%61lice"),
            Some(TelegramLink::Profile { username: "alice".into() })
        );
        // Fragment is not part of the route.
        assert!(matches!(
            parse_telegram_link("https://t.me/alice#frag"),
            Some(TelegramLink::Profile { .. })
        ));
        // www alias and default port spelling.
        assert!(matches!(
            parse_telegram_link("https://www.t.me:443/alice"),
            Some(TelegramLink::Profile { .. })
        ));
    }

    #[test]
    fn builders_round_trip_and_reject() {
        let cases: Vec<(Url, TelegramLink)> = vec![
            (profile_url("alice").unwrap(), TelegramLink::Profile { username: "alice".into() }),
            (user_id_url(17).unwrap(), TelegramLink::UserId(17)),
            (custom_emoji_url(42).unwrap(), TelegramLink::CustomEmojiFallback { id: 42 }),
            (
                message_url_username("example_channel", 42, Some(3), Some(17), None).unwrap(),
                TelegramLink::Message {
                    peer: TelegramPeer::Username("example_channel".into()),
                    message_id: 42,
                    topic_id: Some(3),
                    comment_id: Some(17),
                    thread_id: None,
                },
            ),
            (
                private_message_url(1932061163, 42, None, None, Some(1)).unwrap(),
                TelegramLink::Message {
                    peer: TelegramPeer::ChatId(-1_001_932_061_163),
                    message_id: 42,
                    topic_id: None,
                    comment_id: None,
                    thread_id: Some(1),
                },
            ),
            (
                bot_start_url("some_bot", &BotStartKind::Start, "abc_123", None).unwrap(),
                TelegramLink::BotStart {
                    username: "some_bot".into(),
                    kind: BotStartKind::Start,
                    payload: "abc_123".into(),
                    app: None,
                },
            ),
            (
                bot_start_url("some_bot", &BotStartKind::StartApp, "pay", Some("shopapp")).unwrap(),
                TelegramLink::BotStart {
                    username: "some_bot".into(),
                    kind: BotStartKind::StartApp,
                    payload: "pay".into(),
                    app: Some("shopapp".into()),
                },
            ),
            (
                invite_url("AbC123Invite").unwrap(),
                TelegramLink::Invite { hash: "AbC123Invite".into() },
            ),
            (
                story_url("gnome_ru", 420).unwrap(),
                TelegramLink::Story { username: "gnome_ru".into(), story_id: 420 },
            ),
        ];
        for (url, expected) in &cases {
            assert_eq!(parse_telegram_link(url.as_str()), Some(expected.clone()), "{url}");
            assert_eq!(
                normalize_telegram_url(url.as_str()).as_deref(),
                Some(url.as_str()),
                "canonical {url}"
            );
        }
        // Builders preserve username case (core compatibility); the parser
        // canonicalizes to lowercase, so normalization lowercases.
        assert_eq!(profile_url("Alice").unwrap().as_str(), "https://t.me/Alice");
        assert_eq!(
            normalize_telegram_url("https://t.me/Alice").as_deref(),
            Some("https://t.me/alice")
        );
        // Rejections: no fabricated URLs for non-representable values.
        assert!(profile_url("a b").is_none());
        assert!(profile_url("_alice").is_none());
        assert!(profile_url("alice_").is_none());
        assert!(profile_url("al__ice").is_none());
        assert!(user_id_url(0).is_none());
        assert!(message_url_username("alice", 0, None, None, None).is_none());
        assert!(private_message_url(0, 1, None, None, None).is_none());
        assert!(private_message_url(-100, 1, None, None, None).is_none());
        assert!(bot_start_url("some_bot", &BotStartKind::Start, "", None).is_none());
        assert!(bot_start_url("some_bot", &BotStartKind::Start, "bad payload!", None).is_none());
        assert!(invite_url("123456").is_none());
        assert!(invite_url("").is_none());
    }

    #[test]
    fn builders_more_roundtrips_and_rejections() {
        // joinchat / invite spellings parse back to Invite.
        assert_eq!(
            parse_telegram_link(joinchat_url("AbC_123-xyz").unwrap().as_str()),
            Some(TelegramLink::Invite { hash: "AbC_123-xyz".into() })
        );
        assert!(joinchat_url("").is_none());
        assert!(joinchat_url("bad hash!").is_none());
        assert!(invite_url("bad hash!").is_none());
        // resolve/privatepost round-trips with thread+comment context.
        assert_eq!(
            parse_telegram_link(resolve_post_url("durov", 42, Some(3), Some(7)).unwrap().as_str()),
            Some(TelegramLink::Message {
                peer: TelegramPeer::Username("durov".into()),
                message_id: 42,
                topic_id: None,
                comment_id: Some(7),
                thread_id: Some(3),
            })
        );
        assert!(resolve_post_url("durov", 0, None, None).is_none());
        assert!(resolve_post_url("bad name", 1, None, None).is_none());
        assert!(resolve_post_url("durov", 1, Some(0), None).is_none());
        assert!(resolve_post_url("durov", 1, None, Some(-2)).is_none());
        assert_eq!(
            parse_telegram_link(
                privatepost_url(1932061163, 42, Some(3), Some(7)).unwrap().as_str()
            ),
            Some(TelegramLink::Message {
                peer: TelegramPeer::ChatId(-1_001_932_061_163),
                message_id: 42,
                topic_id: None,
                comment_id: Some(7),
                thread_id: Some(3),
            })
        );
        assert!(privatepost_url(0, 1, None, None).is_none());
        assert!(privatepost_url(1_000_000_000_000, 1, None, None).is_none());
        assert!(privatepost_url(5, 0, None, None).is_none());
        assert!(privatepost_url(5, 1, Some(0), None).is_none());
        // Story/share/time builders.
        assert!(story_url("gnome_ru", 0).is_none());
        assert!(story_url("bad name", 1).is_none());
        assert!(story_url("gnome_ru", -1).is_none());
        let share = share_url("https://example.org/a?b=c&d=e").unwrap();
        assert_eq!(
            parse_telegram_link(share.as_str()),
            Some(TelegramLink::Share { url: Some("https://example.org/a?b=c&d=e".into()) })
        );
        assert!(share_url("").is_none());
        assert!(share_url(&"x".repeat(crate::MAX_URL_BYTES + 1)).is_none());
        assert_eq!(
            time_url(1_647_531_900, "wDT").unwrap().as_str(),
            "tg://time?unix=1647531900&format=wDT"
        );
        assert!(time_url(0, "wDT").is_none());
        assert!(time_url(-5, "wDT").is_none());
        assert!(time_url(5, "").is_none());
        assert!(time_url(5, &"f".repeat(129)).is_none());
        // Bot-start variant branches.
        assert_eq!(
            parse_telegram_link(
                bot_start_url("some_bot", &BotStartKind::StartGroup, "", None).unwrap().as_str()
            ),
            Some(TelegramLink::BotStart {
                username: "some_bot".into(),
                kind: BotStartKind::StartGroup,
                payload: String::new(),
                app: None,
            })
        );
        assert!(matches!(
            parse_telegram_link(
                bot_start_url("some_bot", &BotStartKind::StartChannel, "chan", None)
                    .unwrap()
                    .as_str()
            ),
            Some(TelegramLink::BotStart { kind: BotStartKind::StartChannel, .. })
        ));
        assert!(bot_start_url("some_bot", &BotStartKind::Start, "ok", Some("shopapp")).is_none());
        assert!(bot_start_url("some_bot", &BotStartKind::StartApp, "ok", Some("ab")).is_none());
        assert!(bot_start_url("some_bot", &BotStartKind::StartApp, "", None).is_none());
        assert!(bot_start_url("some_bot", &BotStartKind::Start, &"p".repeat(65), None).is_none());
        assert!(
            bot_start_url("some_bot", &BotStartKind::StartGroup, "ok", Some("shopapp")).is_none()
        );
        // DM openmessage has no t.me form: normalize falls back to the
        // WHATWG-normalized original spelling.
        assert_eq!(
            normalize_telegram_url("tg://openmessage?user_id=777&message_id=5").as_deref(),
            Some("tg://openmessage?user_id=777&message_id=5")
        );
        // Reserved/other normalization is idempotent on the original.
        let reserved = "https://t.me/login?token=abc#frag";
        assert_eq!(
            normalize_telegram_url(reserved).as_deref(),
            Some("https://t.me/login?token=abc")
        );
    }

    #[test]
    fn email_and_parse_url_edges() {
        use crate::{is_email_address, parse_url};
        assert!(is_email_address("a@b.com"));
        assert!(is_email_address("first.last+tag@sub.example.co.uk"));
        assert!(!is_email_address("a@b.c"));
        assert!(!is_email_address("a@b.toolongtld"));
        assert!(!is_email_address("a@-b.com"));
        assert!(!is_email_address("a@b-.com"));
        assert!(!is_email_address("a@b..com"));
        assert!(!is_email_address("@b.com"));
        assert!(!is_email_address("a@"));
        assert!(!is_email_address("a b@c.com"));
        assert!(!is_email_address("a@b@c.com"));
        assert!(!is_email_address(&format!("{}@b.com", "a".repeat(40))));
        // Underscore is allowed in non-TLD domain labels (TDLib rule).
        assert!(is_email_address("a@b_c.com"));
        // parse_url scheme/length/whitespace policy.
        assert!(parse_url("ftp://example.org").is_none());
        assert!(parse_url("example.org/a b").is_none());
        assert!(parse_url("").is_none());
        assert!(parse_url(&format!("https://example.org/{}", "a".repeat(crate::MAX_URL_BYTES)))
            .is_none());
        assert!(parse_url("mailto:a@b.com").is_none());
        assert!(parse_url("tg://user?id=1").is_some());
        assert!(crate::parse_whatwg_url("ftp://example.org").is_ok());
        assert!(crate::parse_whatwg_url("not a url").is_err());
    }

    #[test]
    fn normalize_idempotent_for_s_collisions() {
        // Fuzz regression (crash-562290bee): `S.t.me/S79` parsed via the
        // subdomain branch as a direct web-app link for user "s", but the
        // rebuilt alias form `t.me/s/S79` re-parses through the `/s/`
        // preview-strip rule. Normalization must be idempotent.
        for input in
            ["S.t.me/S79", "https://t.me/s/S79", "https://s.t.me/123", "https://t.me/s/123"]
        {
            let once = normalize_telegram_url(input).unwrap_or_else(|| input.to_string());
            let twice = normalize_telegram_url(&once).unwrap_or_else(|| once.clone());
            assert_eq!(twice, once, "normalize not idempotent for {input}");
        }
        assert!(message_url_username("s", 42, None, None, None).is_none());
        assert!(message_url_username("S", 42, Some(1), None, None).is_none());
        assert!(bot_start_url("s", &BotStartKind::StartApp, "", Some("shopapp")).is_none());
        // Query-form start links for user "s" remain representable.
        assert!(bot_start_url("s", &BotStartKind::Start, "payload", None).is_some());
        assert!(profile_url("s").is_some());
    }

    #[test]
    fn normalize_idempotent_for_emoji_fragment() {
        // Fuzz regression (crash-fe7a4bac): fragment made the strict
        // custom-emoji spelling fail on the first pass (Other fallback
        // kept `09`), then succeed on the fragment-stripped second pass.
        for input in ["tg://emoji?id=09#coS/t/\u{1}\u{0}\u{0}s", "tg://emoji?id=42#fragment"] {
            let once = normalize_telegram_url(input).unwrap();
            let twice = normalize_telegram_url(&once).unwrap();
            assert_eq!(twice, once, "normalize not idempotent for {input}");
        }
        assert_eq!(
            parse_telegram_link("tg://emoji?id=42#fragment"),
            Some(TelegramLink::CustomEmojiFallback { id: 42 })
        );
        // The strict standalone parser stays strict about fragments.
        assert_eq!(parse_custom_emoji_uri("tg://emoji?id=42#fragment"), None);
    }

    #[test]
    fn normalize_idempotent_for_uppercase_emoji_scheme() {
        // Fuzz regression (crash-41d3fa5a): `tG://emoji?id=092#JJJ`
        // classified as Other on the raw spelling but as custom-emoji
        // after WHATWG normalization lowered the scheme.
        for input in ["tG://emoji?id=092#JJJJJJJJJJJJJJJJJJJc/s", "TG://EMOJI?id=00042"] {
            let once = normalize_telegram_url(input).unwrap();
            let twice = normalize_telegram_url(&once).unwrap();
            assert_eq!(twice, once, "normalize not idempotent for {input}");
        }
        assert_eq!(
            normalize_telegram_url("tG://emoji?id=092#x").as_deref(),
            Some("tg://emoji?id=92")
        );
    }

    #[test]
    fn username_validity_is_tdlib_link_domain() {
        assert!(is_valid_telegram_username("a"));
        assert!(is_valid_telegram_username("alice"));
        assert!(is_valid_telegram_username("A1_b2"));
        assert!(!is_valid_telegram_username("1alice"));
        assert!(!is_valid_telegram_username("alice_"));
        assert!(!is_valid_telegram_username("al__ice"));
        assert!(!is_valid_telegram_username(""));
        assert!(!is_valid_telegram_username(&"a".repeat(33)));
    }
}
