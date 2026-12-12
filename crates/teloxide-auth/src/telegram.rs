//! Telegram identity proof verification.
//!
//! Two provider flows are supported, both HMAC-SHA256 over a sorted
//! `key=value` data-check string with constant-time comparison and
//! `auth_date` freshness (fail closed everywhere):
//!
//! - **Login widget** (legacy `LoginUrl`/widget payload): secret key is
//!   `SHA256(bot_token)`, fields are the widget's flat key/value pairs.
//! - **Mini App `initData`**: secret key is `HMAC-SHA256(key="WebAppData",
//!   msg=bot_token)`, pairs come from the URL query string and the `user` field
//!   is JSON.
//!
//! Telegram OIDC (discovery + ID-token validation) is a planned provider
//! behind the same [`IdentityProvider`](crate::IdentityProvider) contract;
//! it is intentionally not faked here.

use hmac::{Hmac, KeyInit, Mac};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::{error::AuthError, identity::AuthenticatedIdentity};

/// Clock-skew allowance for `auth_date` in the future (seconds).
pub const MAX_FUTURE_SKEW_SECONDS: i64 = 300;

type HmacSha256 = Hmac<Sha256>;

fn hmac_sha256_hex(key: &[u8], message: &[u8]) -> String {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts keys of any length");
    mac.update(message);
    mac.finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect()
}

fn hashes_equal(expected_hex: &str, provided: &str) -> bool {
    let provided = provided.trim().to_ascii_lowercase();
    expected_hex.as_bytes().ct_eq(provided.as_bytes()).into()
}

fn check_freshness(auth_date: i64, now_unix: i64, max_age_seconds: i64) -> Result<(), AuthError> {
    // Saturating arithmetic: auth_date is fully attacker-controlled and
    // must never overflow into a freshness bypass (or a debug panic).
    if auth_date > now_unix.saturating_add(MAX_FUTURE_SKEW_SECONDS)
        || now_unix.saturating_sub(auth_date) > max_age_seconds
    {
        return Err(AuthError::Expired);
    }
    Ok(())
}

fn check_bot_token(bot_token: &str) -> Result<(), AuthError> {
    // An empty/misconfigured token makes the HMAC key publicly computable:
    // anyone could forge proofs for arbitrary user ids. Fail closed before
    // any signature work.
    if bot_token.trim().is_empty() {
        return Err(AuthError::MalformedInput("bot_token"));
    }
    Ok(())
}

fn sorted_check_string(pairs: &[(String, String)]) -> String {
    let mut sorted: Vec<&(String, String)> = pairs.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    sorted.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("\n")
}

/// Telegram Login widget payload (already parsed by the consumer from the
/// widget redirect/query parameters).
///
/// The consumer must reject unknown or duplicate widget parameters before
/// building this struct: fields outside the known set are signed by
/// Telegram but dropped here, and re-parsing them downstream with a
/// different parser could disagree with the verified identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginWidget {
    pub id: i64,
    pub first_name: String,
    pub last_name: Option<String>,
    pub username: Option<String>,
    pub photo_url: Option<String>,
    pub auth_date: i64,
    pub hash: String,
}

impl LoginWidget {
    fn check_string(&self) -> String {
        let mut pairs: Vec<(String, String)> = vec![
            ("auth_date".to_owned(), self.auth_date.to_string()),
            ("first_name".to_owned(), self.first_name.clone()),
            ("id".to_owned(), self.id.to_string()),
        ];
        if let Some(last_name) = &self.last_name {
            pairs.push(("last_name".to_owned(), last_name.clone()));
        }
        if let Some(photo_url) = &self.photo_url {
            pairs.push(("photo_url".to_owned(), photo_url.clone()));
        }
        if let Some(username) = &self.username {
            pairs.push(("username".to_owned(), username.clone()));
        }
        sorted_check_string(&pairs)
    }
}

/// Verifies a Telegram Login widget payload against `bot_token`.
///
/// `max_age_seconds` bounds `auth_date` age (widget payloads are typically
/// short-lived browser redirects; consumers should pass minutes, not days).
pub fn verify_login_widget(
    widget: &LoginWidget,
    bot_token: &str,
    now_unix: i64,
    max_age_seconds: i64,
) -> Result<AuthenticatedIdentity, AuthError> {
    check_bot_token(bot_token)?;
    if widget.id <= 0 {
        return Err(AuthError::MalformedInput("id must be positive"));
    }
    check_freshness(widget.auth_date, now_unix, max_age_seconds)?;
    let secret = Sha256::digest(bot_token.as_bytes());
    let expected = hmac_sha256_hex(&secret, widget.check_string().as_bytes());
    if !hashes_equal(&expected, &widget.hash) {
        return Err(AuthError::InvalidSignature);
    }
    Ok(AuthenticatedIdentity {
        provider: "telegram-widget".to_owned(),
        subject: widget.id.to_string(),
        display_name: Some(widget.first_name.clone()),
        username: widget.username.clone(),
        auth_time_unix: widget.auth_date,
    })
}

/// User object embedded in Mini App `initData`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct MiniAppUser {
    pub id: i64,
    #[serde(default)]
    pub is_bot: bool,
    pub first_name: String,
    #[serde(default)]
    pub last_name: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub language_code: Option<String>,
}

/// Verifies Mini App `initData` (raw query string as sent by the client)
/// against `bot_token` and returns the embedded user identity.
pub fn verify_init_data(
    init_data: &str,
    bot_token: &str,
    now_unix: i64,
    max_age_seconds: i64,
) -> Result<AuthenticatedIdentity, AuthError> {
    check_bot_token(bot_token)?;
    if init_data.len() > 8192 {
        return Err(AuthError::MalformedInput("init_data"));
    }
    let pairs: Vec<(String, String)> = url::form_urlencoded::parse(init_data.as_bytes())
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    // Reject duplicate keys outright: Telegram never sends them, and
    // first-wins vs last-wins parser differentials are a classic bypass.
    {
        let mut seen = std::collections::HashSet::new();
        for (k, _) in &pairs {
            if !seen.insert(k.as_str()) {
                return Err(AuthError::MalformedInput("duplicate field"));
            }
        }
    }
    let (hash, auth_date_raw) = {
        let get = |name: &str| pairs.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
        (
            get("hash").ok_or(AuthError::MalformedInput("hash"))?,
            get("auth_date").ok_or(AuthError::MalformedInput("auth_date"))?,
        )
    };
    let auth_date: i64 =
        auth_date_raw.parse().map_err(|_| AuthError::MalformedInput("auth_date"))?;
    check_freshness(auth_date, now_unix, max_age_seconds)?;

    let data_pairs: Vec<(String, String)> =
        pairs.into_iter().filter(|(k, _)| k != "hash").collect();
    let check_string = sorted_check_string(&data_pairs);
    let secret = {
        let mut mac =
            HmacSha256::new_from_slice(b"WebAppData").expect("HMAC accepts keys of any length");
        mac.update(bot_token.as_bytes());
        mac.finalize().into_bytes()
    };
    let expected = hmac_sha256_hex(&secret, check_string.as_bytes());
    if !hashes_equal(&expected, &hash) {
        return Err(AuthError::InvalidSignature);
    }

    let user_raw = data_pairs
        .iter()
        .find(|(k, _)| k == "user")
        .map(|(_, v)| v.clone())
        .ok_or(AuthError::MalformedInput("user"))?;
    let user: MiniAppUser =
        serde_json::from_str(&user_raw).map_err(|_| AuthError::MalformedInput("user"))?;
    if user.id <= 0 {
        return Err(AuthError::MalformedInput("user.id must be positive"));
    }
    if user.is_bot {
        // Bot accounts are not human principals in this namespace.
        return Err(AuthError::MalformedInput("user is a bot"));
    }
    Ok(AuthenticatedIdentity {
        provider: "telegram-miniapp".to_owned(),
        subject: user.id.to_string(),
        display_name: Some(user.first_name.clone()),
        username: user.username.clone(),
        auth_time_unix: auth_date,
    })
}

/// Stateful Login-widget verifier (token + freshness policy bound at
/// construction; empty tokens are rejected).
#[derive(Clone)]
pub struct TelegramWidgetVerifier {
    bot_token: String,
    max_age_seconds: i64,
}

impl std::fmt::Debug for TelegramWidgetVerifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TelegramWidgetVerifier")
            .field("bot_token", &"<redacted>")
            .field("max_age_seconds", &self.max_age_seconds)
            .finish()
    }
}

impl TelegramWidgetVerifier {
    pub fn new(bot_token: impl Into<String>, max_age_seconds: i64) -> Result<Self, AuthError> {
        let bot_token = bot_token.into();
        check_bot_token(&bot_token)?;
        Ok(Self { bot_token, max_age_seconds })
    }
}

impl crate::identity::IdentityProvider<LoginWidget> for TelegramWidgetVerifier {
    fn provider_id(&self) -> &str {
        "telegram-widget"
    }

    fn verify(
        &self,
        proof: &LoginWidget,
        now_unix: i64,
    ) -> Result<AuthenticatedIdentity, AuthError> {
        verify_login_widget(proof, &self.bot_token, now_unix, self.max_age_seconds)
    }
}

/// Stateful Mini App `initData` verifier.
#[derive(Clone)]
pub struct MiniAppVerifier {
    bot_token: String,
    max_age_seconds: i64,
}

impl std::fmt::Debug for MiniAppVerifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MiniAppVerifier")
            .field("bot_token", &"<redacted>")
            .field("max_age_seconds", &self.max_age_seconds)
            .finish()
    }
}

impl MiniAppVerifier {
    pub fn new(bot_token: impl Into<String>, max_age_seconds: i64) -> Result<Self, AuthError> {
        let bot_token = bot_token.into();
        check_bot_token(&bot_token)?;
        Ok(Self { bot_token, max_age_seconds })
    }
}

impl crate::identity::IdentityProvider<str> for MiniAppVerifier {
    fn provider_id(&self) -> &str {
        "telegram-miniapp"
    }

    fn verify(&self, proof: &str, now_unix: i64) -> Result<AuthenticatedIdentity, AuthError> {
        verify_init_data(proof, &self.bot_token, now_unix, self.max_age_seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "110201543:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw";
    const NOW: i64 = 1_700_000_100;

    fn widget_hash(widget: &LoginWidget) -> String {
        let secret = Sha256::digest(TOKEN.as_bytes());
        hmac_sha256_hex(&secret, widget.check_string().as_bytes())
    }

    fn sample_widget() -> LoginWidget {
        let mut w = LoginWidget {
            id: 42,
            first_name: "Ada".to_owned(),
            last_name: Some("Lovelace".to_owned()),
            username: Some("ada".to_owned()),
            photo_url: None,
            auth_date: NOW - 10,
            hash: String::new(),
        };
        w.hash = widget_hash(&w);
        w
    }

    #[test]
    fn widget_valid_signature_verifies() {
        let identity = verify_login_widget(&sample_widget(), TOKEN, NOW, 300).unwrap();
        assert_eq!(identity.provider, "telegram-widget");
        assert_eq!(identity.subject, "42");
        assert_eq!(identity.username.as_deref(), Some("ada"));
    }

    #[test]
    fn widget_tampered_field_fails() {
        let mut w = sample_widget();
        w.first_name = "Mallory".to_owned();
        assert_eq!(verify_login_widget(&w, TOKEN, NOW, 300), Err(AuthError::InvalidSignature));
    }

    #[test]
    fn widget_wrong_token_fails() {
        let w = sample_widget();
        assert_eq!(
            verify_login_widget(&w, "999:WRONG", NOW, 300),
            Err(AuthError::InvalidSignature)
        );
    }

    #[test]
    fn widget_stale_auth_date_fails() {
        let mut w = sample_widget();
        w.auth_date = NOW - 3600;
        w.hash = widget_hash(&w);
        assert_eq!(verify_login_widget(&w, TOKEN, NOW, 300), Err(AuthError::Expired));
    }

    fn init_data_with_user(user_json: &str, auth_date: i64) -> String {
        let mut pairs: Vec<(String, String)> = vec![
            ("auth_date".to_owned(), auth_date.to_string()),
            ("query_id".to_owned(), "AAH1".to_owned()),
            ("user".to_owned(), user_json.to_owned()),
        ];
        pairs.sort_by(|a, b| a.0.cmp(&b.0));
        let check_string =
            pairs.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("\n");
        let secret = {
            let mut mac = HmacSha256::new_from_slice(b"WebAppData").unwrap();
            mac.update(TOKEN.as_bytes());
            mac.finalize().into_bytes()
        };
        let hash = hmac_sha256_hex(&secret, check_string.as_bytes());
        let mut encoded: Vec<String> = pairs
            .iter()
            .map(|(k, v)| {
                format!(
                    "{}={}",
                    url::form_urlencoded::byte_serialize(k.as_bytes()).collect::<String>(),
                    url::form_urlencoded::byte_serialize(v.as_bytes()).collect::<String>()
                )
            })
            .collect();
        encoded.push(format!("hash={hash}"));
        encoded.join("&")
    }

    #[test]
    fn init_data_valid_verifies_and_parses_user() {
        let user = r#"{"id":123,"first_name":"Ada","username":"ada","language_code":"en"}"#;
        let raw = init_data_with_user(user, NOW - 5);
        let identity = verify_init_data(&raw, TOKEN, NOW, 300).unwrap();
        assert_eq!(identity.provider, "telegram-miniapp");
        assert_eq!(identity.subject, "123");
        assert_eq!(identity.display_name.as_deref(), Some("Ada"));
    }

    #[test]
    fn verifier_debug_redacts_bot_token() {
        let verifier = TelegramWidgetVerifier::new("123456:SECRETTOKEN", 300).unwrap();
        let dbg = format!("{verifier:?}");
        assert!(!dbg.contains("SECRETTOKEN"), "bot token leaked: {dbg}");
        let verifier = MiniAppVerifier::new("123456:SECRETTOKEN", 300).unwrap();
        let dbg = format!("{verifier:?}");
        assert!(!dbg.contains("SECRETTOKEN"), "bot token leaked: {dbg}");
        // Empty tokens are rejected at construction, too.
        assert!(TelegramWidgetVerifier::new("", 300).is_err());
        assert!(MiniAppVerifier::new("   ", 300).is_err());
    }

    #[test]
    fn freshness_extreme_auth_dates_fail_closed_without_panic() {
        // Attacker-controlled auth_date must saturate, never overflow
        // into a freshness bypass (or a debug-build panic).
        assert!(check_freshness(i64::MIN, 1_700_000_000, 3600).is_err());
        assert!(check_freshness(i64::MAX, 1_700_000_000, 3600).is_err());
        assert!(check_freshness(-1, 1_700_000_000, 3600).is_err());
        assert!(check_freshness(1_700_000_000 - 3599, 1_700_000_000, 3600).is_ok());
    }

    #[test]
    fn init_data_tampered_user_fails() {
        let user = r#"{"id":123,"first_name":"Ada"}"#;
        let mut raw = init_data_with_user(user, NOW - 5);
        raw = raw.replace("Ada", "Mallory");
        assert_eq!(verify_init_data(&raw, TOKEN, NOW, 300), Err(AuthError::InvalidSignature));
    }

    #[test]
    fn init_data_missing_hash_fails_closed() {
        assert_eq!(
            verify_init_data("auth_date=1700000000&user=%7B%7D", TOKEN, NOW, 300),
            Err(AuthError::MalformedInput("hash"))
        );
    }
}
