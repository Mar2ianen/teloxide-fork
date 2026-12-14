//! OAuth2 authorization-server core over `teloxide-storage` V2.
//!
//! Protocol state machines only: no HTTP, no sessions, no policy. The
//! consumer authenticates the principal first (any identity provider),
//! then calls [`OAuthServer::authorize`] (or the bot-confirmation variant).
//!
//! Security invariants enforced here:
//! - authorization codes are single-use (CAS-consumed), short-lived,
//!   PKCE-S256-bound, client- and redirect-bound;
//! - all secrets/codes/tokens are stored only as SHA-256 hashes and compared in
//!   constant time; plaintext authorization codes are never stored (the bot
//!   flow mints the code at poll time, after the take-once CAS);
//! - refresh rotation is CAS-atomic with family reuse detection, an absolute
//!   family lifetime cap, and a short grace window so a benign concurrent retry
//!   is not mistaken for theft;
//! - access tokens are resource-bound at issuance (`resource` parameter) and
//!   [`OAuthServer::validate_access`] cannot silently skip the audience check:
//!   `None` only accepts tokens issued without a resource;
//! - scope checks fail closed (empty scope grants nothing), and grants are
//!   re-validated against the current client record at exchange and refresh;
//! - registration validates redirect URIs (https, or http loopback only);
//! - a missing/corrupt token-family record fails closed everywhere.
//!
//! The transport layer MUST rate-limit the token, revoke, confirm and poll
//! endpoints: this core bounds code-exchange and confirmation attempts
//! (lockout), but online guessing against a public endpoint is the
//! transport's responsibility.

use std::sync::Arc;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use teloxide_storage::v2::{
    ConditionalOutcome, InsertOutcome, KvStorage, Observed, Scope, ScopedKey, StorageError,
    VersionedStorage,
};

use crate::{
    error::OAuthError,
    identity::{normalize_scopes, random_token, sha256_hex, AuthenticatedIdentity, Principal},
};

/// Server configuration (consumer policy, lifetimes in seconds).
#[derive(Clone, Debug)]
pub struct OAuthConfig {
    /// Public issuer identifier (discovery `issuer`), e.g. the AS base URL.
    pub issuer: String,
    pub code_ttl_seconds: i64,
    pub access_ttl_seconds: i64,
    pub refresh_ttl_seconds: i64,
    /// Confirmation-code lifetime for bot-mediated authorization.
    pub confirmation_ttl_seconds: i64,
    /// Absolute token-family lifetime from first mint (refresh sliding
    /// renewal cannot extend past this).
    pub family_ttl_seconds: i64,
    /// Seconds during which presenting an already-rotated refresh token is
    /// treated as a benign concurrent retry (plain `invalid_grant`)
    /// instead of reuse theft (family revocation).
    pub refresh_reuse_grace_seconds: i64,
    /// Scopes this server will ever issue.
    pub supported_scopes: Vec<String>,
    /// Whether public clients (PKCE-only, no secret) may register.
    pub allow_public_clients: bool,
}

impl OAuthConfig {
    /// Validates issuer and positive lifetimes. Static messages only.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.issuer.trim().is_empty() {
            return Err("issuer must be a non-empty absolute identifier");
        }
        if self.refresh_reuse_grace_seconds > 3600 {
            return Err("refresh_reuse_grace_seconds must be <= 3600");
        }
        if self.code_ttl_seconds <= 0
            || self.access_ttl_seconds <= 0
            || self.refresh_ttl_seconds <= 0
            || self.confirmation_ttl_seconds <= 0
            || self.family_ttl_seconds <= 0
            || self.refresh_reuse_grace_seconds < 0
        {
            return Err("token lifetimes must be positive");
        }
        if self.supported_scopes.is_empty() {
            return Err("supported_scopes must be non-empty");
        }
        Ok(())
    }
}

impl Default for OAuthConfig {
    fn default() -> Self {
        Self {
            issuer: String::new(),
            code_ttl_seconds: 600,
            access_ttl_seconds: 28_800,
            refresh_ttl_seconds: 30 * 86_400,
            confirmation_ttl_seconds: 600,
            family_ttl_seconds: 90 * 86_400,
            refresh_reuse_grace_seconds: 30,
            supported_scopes: Vec::new(),
            allow_public_clients: false,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientRecord {
    pub client_id: String,
    pub redirect_uris: Vec<String>,
    pub grant_types: Vec<String>,
    pub scopes: String,
    pub secret_hash: Option<String>,
    pub created_at_unix: i64,
}

impl std::fmt::Debug for ClientRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientRecord")
            .field("client_id", &self.client_id)
            .field("redirect_uris", &self.redirect_uris)
            .field("grant_types", &self.grant_types)
            .field("scopes", &self.scopes)
            .field("has_secret", &self.secret_hash.is_some())
            .field("created_at_unix", &self.created_at_unix)
            .finish()
    }
}

#[derive(Clone, Debug)]
pub struct RegisterClientRequest {
    pub redirect_uris: Vec<String>,
    pub grant_types: Vec<String>,
    pub scopes: String,
    /// `true` registers a confidential client (secret issued).
    pub confidential: bool,
}

#[derive(Clone, Serialize)]
pub struct RegisteredClient {
    pub client_id: String,
    /// Plaintext secret, returned exactly once (confidential clients only).
    pub client_secret: Option<String>,
    pub redirect_uris: Vec<String>,
    pub scopes: String,
}

impl std::fmt::Debug for RegisteredClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RegisteredClient")
            .field("client_id", &self.client_id)
            .field("has_secret", &self.client_secret.is_some())
            .field("redirect_uris", &self.redirect_uris)
            .field("scopes", &self.scopes)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct CodeRecord {
    client_id: String,
    redirect_uri: String,
    code_challenge: String,
    scope: String,
    resource: Option<String>,
    provider: String,
    subject: String,
    display_name: Option<String>,
    username: Option<String>,
    expires_at_unix: i64,
    used: bool,
    #[serde(default)]
    failed_attempts: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum TokenKind {
    Access,
    Refresh,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct TokenRecord {
    kind: TokenKind,
    client_id: String,
    provider: String,
    subject: String,
    display_name: Option<String>,
    username: Option<String>,
    scope: String,
    resource: Option<String>,
    family_id: String,
    expires_at_unix: i64,
    revoked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    replaced_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rotated_at_unix: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct FamilyRecord {
    revoked: bool,
    token_hashes: Vec<String>,
    #[serde(default)]
    expires_at_unix: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ConfirmRecord {
    authorize_id: String,
    expires_at_unix: i64,
    consumed: bool,
    identity: Option<AuthenticatedIdentity>,
    #[serde(default)]
    attempts: u32,
    #[serde(default)]
    locked: bool,
    /// Set when the browser has taken the authorization code. The code
    /// itself is minted at poll time and never stored in plaintext.
    #[serde(default)]
    code_taken: bool,
}

/// Authorization request parameters (principal already authenticated).
#[derive(Clone)]
pub struct AuthorizeRequest {
    pub client_id: String,
    pub redirect_uri: String,
    pub scope: String,
    pub state: Option<String>,
    pub code_challenge: String,
    pub code_challenge_method: String,
    pub resource: Option<String>,
}

impl std::fmt::Debug for AuthorizeRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthorizeRequest")
            .field("client_id", &self.client_id)
            .field("redirect_uri", &self.redirect_uri)
            .field("scope", &self.scope)
            .field("has_state", &self.state.is_some())
            .field("code_challenge", &self.code_challenge)
            .field("code_challenge_method", &self.code_challenge_method)
            .field("resource", &self.resource)
            .finish()
    }
}

#[derive(Clone)]
pub struct TokenPair {
    pub access_token: String,
    /// Present only when the client holds the `refresh_token` grant.
    pub refresh_token: Option<String>,
    pub token_type: &'static str,
    pub expires_in: i64,
    pub scope: String,
    pub resource: Option<String>,
}

impl std::fmt::Debug for TokenPair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenPair")
            .field("has_access_token", &true)
            .field("has_refresh_token", &self.refresh_token.is_some())
            .field("token_type", &self.token_type)
            .field("expires_in", &self.expires_in)
            .field("scope", &self.scope)
            .field("resource", &self.resource)
            .finish_non_exhaustive()
    }
}

/// Result of polling a bot-mediated authorization by its context id.
#[derive(Clone, PartialEq, Eq)]
pub enum BotAuthorizationStatus {
    Pending,
    /// Take-once authorization code for the browser redirect.
    Ready {
        code: String,
    },
    /// The authorization code was already taken by an earlier poll.
    Consumed,
    Expired,
    Unknown,
}

impl std::fmt::Debug for BotAuthorizationStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Pending => f.write_str("Pending"),
            Self::Ready { .. } => f.write_str("Ready { code: <redacted> }"),
            Self::Consumed => f.write_str("Consumed"),
            Self::Expired => f.write_str("Expired"),
            Self::Unknown => f.write_str("Unknown"),
        }
    }
}

/// A validated access-token presentation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedAccess {
    pub principal: Principal,
    pub scope: String,
    pub resource: Option<String>,
    pub expires_at_unix: i64,
}

struct MintParams<'a> {
    client: &'a ClientRecord,
    identity: &'a AuthenticatedIdentity,
    scope: String,
    resource: Option<String>,
    family_id: String,
    access_token: String,
    refresh_token: Option<String>,
    now_unix: i64,
}

fn json_err(err: serde_json::Error) -> OAuthError {
    let _ = err;
    OAuthError::MalformedStoredRecord
}

fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, OAuthError> {
    serde_json::to_vec(value).map_err(|_| OAuthError::MalformedStoredRecord)
}

fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, OAuthError> {
    serde_json::from_slice(bytes).map_err(json_err)
}

fn secrets_equal(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}

fn validate_redirect_uri(uri: &str) -> Result<(), OAuthError> {
    if uri.len() > 2048 {
        return Err(OAuthError::InvalidRequest("redirect_uri is too long"));
    }
    let parsed = url::Url::parse(uri)
        .map_err(|_| OAuthError::InvalidRequest("redirect_uri must be an absolute URI"))?;
    if parsed.fragment().is_some() {
        return Err(OAuthError::InvalidRequest("redirect_uri must not contain a fragment"));
    }
    if parsed.host_str().is_none_or(|host| host.is_empty()) {
        return Err(OAuthError::InvalidRequest("redirect_uri must contain a host"));
    }
    if parsed.username() != "" || parsed.password().is_some() {
        return Err(OAuthError::InvalidRequest("redirect_uri must not contain credentials"));
    }
    let is_loopback =
        matches!(parsed.host_str(), Some("localhost") | Some("127.0.0.1") | Some("[::1]"));
    let scheme_ok = parsed.scheme() == "https" || (parsed.scheme() == "http" && is_loopback);
    if !scheme_ok {
        return Err(OAuthError::InvalidRequest("redirect_uri must use https, or http on loopback"));
    }
    Ok(())
}

fn validate_pkce(challenge: &str, method: &str) -> Result<(), OAuthError> {
    if method != "S256" {
        return Err(OAuthError::InvalidRequest("code_challenge_method must be S256"));
    }
    let valid_len = (43..=128).contains(&challenge.len());
    let valid_chars =
        challenge.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    if !valid_len || !valid_chars {
        return Err(OAuthError::InvalidRequest("code_challenge is malformed"));
    }
    Ok(())
}

fn verify_pkce(verifier: &str, challenge: &str) -> bool {
    let valid_charset =
        verifier.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '~'));
    if !(43..=128).contains(&verifier.len()) || !valid_charset {
        return false;
    }
    let digest = Sha256::digest(verifier.as_bytes());
    let computed = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest);
    secrets_equal(&computed, challenge)
}

/// OAuth2 authorization server over a V2 backend.
pub struct OAuthServer<S> {
    storage: Arc<S>,
    scope: Scope,
    config: OAuthConfig,
}

impl<S> OAuthServer<S>
where
    S: KvStorage<Error = StorageError> + VersionedStorage<Error = StorageError>,
{
    pub fn try_new(storage: Arc<S>, scope: Scope, config: OAuthConfig) -> Result<Self, OAuthError> {
        config.validate().map_err(OAuthError::InvalidRequest)?;
        Ok(Self { storage, scope, config })
    }

    /// Like [`Self::try_new`] but panics on invalid configuration: a
    /// misconfigured authorization server must fail fast at startup,
    /// never half-work with an empty issuer or negative lifetimes.
    pub fn new(storage: Arc<S>, scope: Scope, config: OAuthConfig) -> Self {
        Self::try_new(storage, scope, config).expect("invalid OAuthConfig")
    }

    fn key(&self, suffix: String) -> Result<ScopedKey, OAuthError> {
        Ok(ScopedKey::new(self.scope.clone(), suffix)?)
    }

    async fn get_record<T>(&self, key: &ScopedKey) -> Result<Option<T>, OAuthError>
    where
        T: serde::de::DeserializeOwned,
    {
        match self.storage.get(key).await? {
            Some(bytes) => Ok(Some(decode(&bytes)?)),
            None => Ok(None),
        }
    }

    async fn remove_keys(&self, keys: Vec<ScopedKey>) {
        for k in keys {
            let _ = self.storage.remove(&k).await;
        }
    }

    async fn cas_loop<T, F>(
        &self,
        key: &ScopedKey,
        default: T,
        mut apply: F,
    ) -> Result<(), OAuthError>
    where
        T: Serialize + serde::de::DeserializeOwned + Clone,
        F: FnMut(&mut T) -> bool,
    {
        for _ in 0..16 {
            match self.storage.observe(key).await? {
                Observed::Present { value, version } => {
                    let mut current: T = decode(&value)?;
                    if !apply(&mut current) {
                        return Ok(());
                    }
                    match self.storage.replace_if_version(key, version, encode(&current)?).await? {
                        ConditionalOutcome::Applied => return Ok(()),
                        ConditionalOutcome::Changed { .. } => continue,
                    }
                }
                Observed::Absent { .. } => {
                    let mut fresh = default.clone();
                    if !apply(&mut fresh) {
                        return Ok(());
                    }
                    match self.storage.insert_if_absent(key.clone(), encode(&fresh)?).await? {
                        InsertOutcome::Inserted => return Ok(()),
                        InsertOutcome::Existing { .. } => continue,
                    }
                }
            }
        }
        Err(OAuthError::Storage(StorageError::VersionConflict))
    }

    fn check_scopes(&self, requested: &str, allowed: &str) -> Result<String, OAuthError> {
        let normalized = normalize_scopes(requested);
        if normalized.is_empty() {
            return Err(OAuthError::InvalidScope);
        }
        let allowed_set: Vec<&str> = allowed.split_whitespace().collect();
        let server_set: Vec<&str> =
            self.config.supported_scopes.iter().map(String::as_str).collect();
        for scope in normalized.split_whitespace() {
            if !allowed_set.contains(&scope) || !server_set.contains(&scope) {
                return Err(OAuthError::InvalidScope);
            }
        }
        Ok(normalized)
    }

    fn authenticate_client(
        &self,
        record: &ClientRecord,
        provided_secret: Option<&str>,
    ) -> Result<(), OAuthError> {
        match (&record.secret_hash, provided_secret) {
            (Some(expected_hash), Some(provided)) => {
                let provided_hash = sha256_hex(provided.as_bytes());
                if secrets_equal(expected_hash, &provided_hash) {
                    Ok(())
                } else {
                    Err(OAuthError::InvalidClient)
                }
            }
            (Some(_), None) => Err(OAuthError::InvalidClient),
            (None, _) => {
                if self.config.allow_public_clients {
                    Ok(())
                } else {
                    Err(OAuthError::InvalidClient)
                }
            }
        }
    }

    async fn load_client(&self, client_id: &str) -> Result<ClientRecord, OAuthError> {
        let key = self.key(format!("client:{client_id}"))?;
        self.get_record(&key).await?.ok_or(OAuthError::InvalidClient)
    }

    /// Dynamic client registration (strict): redirect URIs must be https
    /// (or http loopback), grant types and scopes must be subsets of what
    /// this server issues. Client secrets are returned once, stored hashed.
    pub async fn register_client(
        &self,
        req: RegisterClientRequest,
        now_unix: i64,
    ) -> Result<RegisteredClient, OAuthError> {
        if req.redirect_uris.is_empty() || req.redirect_uris.len() > 16 {
            return Err(OAuthError::InvalidRequest(
                "redirect_uris must contain between 1 and 16 entries",
            ));
        }
        for uri in &req.redirect_uris {
            validate_redirect_uri(uri)?;
        }
        const SUPPORTED_GRANTS: [&str; 2] = ["authorization_code", "refresh_token"];
        for grant in &req.grant_types {
            if !SUPPORTED_GRANTS.contains(&grant.as_str()) {
                return Err(OAuthError::InvalidRequest("unsupported grant_type"));
            }
        }
        if !req.grant_types.iter().any(|g| g == "authorization_code") {
            return Err(OAuthError::InvalidRequest("authorization_code grant is required"));
        }
        let scopes = self.check_scopes(
            &req.scopes,
            &normalize_scopes(&self.config.supported_scopes.join(" ")),
        )?;
        if req.confidential {
            // confidential client: secret issued below
        } else if !self.config.allow_public_clients {
            return Err(OAuthError::InvalidRequest(
                "public clients are not accepted by this server",
            ));
        }
        let client_id = random_token(16);
        let (secret_hash, client_secret) = if req.confidential {
            let secret = random_token(32);
            (Some(sha256_hex(secret.as_bytes())), Some(secret))
        } else {
            (None, None)
        };
        let record = ClientRecord {
            client_id: client_id.clone(),
            redirect_uris: req.redirect_uris.clone(),
            grant_types: req.grant_types.clone(),
            scopes: scopes.clone(),
            secret_hash,
            created_at_unix: now_unix,
        };
        let key = self.key(format!("client:{client_id}"))?;
        match self.storage.insert_if_absent(key, encode(&record)?).await? {
            InsertOutcome::Inserted => Ok(RegisteredClient {
                client_id,
                client_secret,
                redirect_uris: req.redirect_uris,
                scopes,
            }),
            InsertOutcome::Existing { .. } => {
                Err(OAuthError::Storage(StorageError::VersionConflict))
            }
        }
    }

    fn validate_authorize_shape(
        &self,
        client: &ClientRecord,
        req: &AuthorizeRequest,
    ) -> Result<String, OAuthError> {
        if !client.redirect_uris.iter().any(|u| u == &req.redirect_uri) {
            return Err(OAuthError::InvalidRequest(
                "redirect_uri is not registered for this client",
            ));
        }
        if !client.grant_types.iter().any(|g| g == "authorization_code") {
            return Err(OAuthError::UnauthorizedClient);
        }
        if matches!(&req.resource, Some(r) if r.is_empty()) {
            return Err(OAuthError::InvalidRequest("resource must be non-empty when present"));
        }
        validate_pkce(&req.code_challenge, &req.code_challenge_method)?;
        self.check_scopes(&req.scope, &client.scopes).map_err(|_| OAuthError::InvalidScope)
    }

    async fn mint_authorization_code(
        &self,
        req: &AuthorizeRequest,
        scope: String,
        identity: &AuthenticatedIdentity,
        now_unix: i64,
    ) -> Result<String, OAuthError> {
        for _ in 0..4 {
            let code = random_token(32);
            let record = CodeRecord {
                client_id: req.client_id.clone(),
                redirect_uri: req.redirect_uri.clone(),
                code_challenge: req.code_challenge.clone(),
                scope: scope.clone(),
                resource: req.resource.clone().filter(|r| !r.is_empty()),
                provider: identity.provider.clone(),
                subject: identity.subject.clone(),
                display_name: identity.display_name.clone(),
                username: identity.username.clone(),
                expires_at_unix: now_unix.saturating_add(self.config.code_ttl_seconds),
                used: false,
                failed_attempts: 0,
            };
            let key = self.key(format!("code:{}", sha256_hex(code.as_bytes())))?;
            match self.storage.insert_if_absent(key, encode(&record)?).await? {
                InsertOutcome::Inserted => return Ok(code),
                InsertOutcome::Existing { .. } => continue,
            }
        }
        Err(OAuthError::Storage(StorageError::VersionConflict))
    }

    /// Direct authorization step for an already-authenticated principal.
    pub async fn authorize(
        &self,
        req: AuthorizeRequest,
        identity: &AuthenticatedIdentity,
        now_unix: i64,
    ) -> Result<String, OAuthError> {
        let client = self.load_client(&req.client_id).await?;
        let scopes = self.validate_authorize_shape(&client, &req)?;
        self.mint_authorization_code(&req, scopes, identity, now_unix).await
    }

    /// Starts a bot-mediated authorization: stores a pending confirmation
    /// and returns the 10-character code to show the user for the bot.
    ///
    /// The confirmation is bound to `authorize_id`: guessing wrong codes
    /// against it counts attempts (see [`Self::confirm_bot_authorization`])
    /// and locks the flow after [`BOT_CONFIRM_MAX_ATTEMPTS`] failures.
    pub async fn begin_bot_authorization(
        &self,
        req: AuthorizeRequest,
        now_unix: i64,
    ) -> Result<BotAuthorizationStarted, OAuthError> {
        let client = self.load_client(&req.client_id).await?;
        let scopes = self.validate_authorize_shape(&client, &req)?;
        let authorize_id = random_token(16);
        let code = confirmation_code();
        let code_hash = sha256_hex(code.as_bytes());
        let record = ConfirmRecord {
            authorize_id: authorize_id.clone(),
            expires_at_unix: now_unix.saturating_add(self.config.confirmation_ttl_seconds),
            consumed: false,
            identity: None,
            attempts: 0,
            locked: false,
            code_taken: false,
        };
        let pending = PendingAuthorize { req: AuthorizeRequestStored::from(req.clone()), scopes };
        let pending_key = self.key(format!("confirm-pending:{authorize_id}"))?;
        let confirm_key = self.key(format!("confirm:{code_hash}"))?;
        let lookup_key = self.key(format!("confirm-lookup:{authorize_id}"))?;
        // Best-effort multi-record setup: on any failure, remove only the
        // records this call inserted so no half-live flow leaks (and a
        // colliding record belonging to another flow is never deleted).
        let mut inserted: Vec<ScopedKey> = Vec::new();
        match self.storage.insert_if_absent(pending_key.clone(), encode(&pending)?).await {
            Ok(InsertOutcome::Inserted) => inserted.push(pending_key),
            Ok(InsertOutcome::Existing { .. }) => {
                return Err(OAuthError::Storage(StorageError::VersionConflict));
            }
            Err(err) => return Err(err.into()),
        }
        match self.storage.insert_if_absent(confirm_key.clone(), encode(&record)?).await {
            Ok(InsertOutcome::Inserted) => inserted.push(confirm_key),
            Ok(InsertOutcome::Existing { .. }) => {
                self.remove_keys(inserted).await;
                return Err(OAuthError::Storage(StorageError::VersionConflict));
            }
            Err(err) => {
                self.remove_keys(inserted).await;
                return Err(err.into());
            }
        }
        match self.storage.insert_if_absent(lookup_key.clone(), code_hash.into_bytes()).await {
            Ok(InsertOutcome::Inserted) => {}
            Ok(InsertOutcome::Existing { .. }) => {
                self.remove_keys(inserted).await;
                return Err(OAuthError::Storage(StorageError::VersionConflict));
            }
            Err(err) => {
                self.remove_keys(inserted).await;
                return Err(err.into());
            }
        }
        Ok(BotAuthorizationStarted { confirmation_code: code, authorize_id })
    }

    /// Completes a bot-mediated authorization with a verified identity.
    ///
    /// The `identity` must come from a bot-side proof verification by the
    /// consumer (e.g. a Telegram message from the authenticated user):
    /// this core cannot authenticate the confirmer channel itself, so it
    /// binds the presented 10-character code to `authorize_id`, counts
    /// failed attempts, and locks the flow after
    /// [`BOT_CONFIRM_MAX_ATTEMPTS`] wrong codes. The authorization code is
    /// NOT minted here; it is minted at poll time (see
    /// [`Self::bot_authorization_result`]) so a plaintext code is never
    /// stored.
    pub async fn confirm_bot_authorization(
        &self,
        authorize_id: &str,
        confirmation_code: &str,
        identity: AuthenticatedIdentity,
        now_unix: i64,
    ) -> Result<String, OAuthError> {
        let lookup_key = self.key(format!("confirm-lookup:{authorize_id}"))?;
        let Some(hash_bytes) = self.storage.get(&lookup_key).await? else {
            return Err(OAuthError::InvalidGrant);
        };
        let code_hash = String::from_utf8_lossy(&hash_bytes).into_owned();
        let key = self.key(format!("confirm:{code_hash}"))?;
        for _ in 0..16 {
            match self.storage.observe(&key).await? {
                Observed::Present { value, version } => {
                    let mut record: ConfirmRecord = decode(&value)?;
                    if record.consumed || record.locked || record.expires_at_unix <= now_unix {
                        return Err(OAuthError::InvalidGrant);
                    }
                    if !secrets_equal(&sha256_hex(confirmation_code.as_bytes()), &code_hash) {
                        record.attempts = record.attempts.saturating_add(1);
                        if record.attempts >= BOT_CONFIRM_MAX_ATTEMPTS {
                            record.locked = true;
                        }
                        match self
                            .storage
                            .replace_if_version(&key, version, encode(&record)?)
                            .await?
                        {
                            ConditionalOutcome::Applied => return Err(OAuthError::InvalidGrant),
                            ConditionalOutcome::Changed { .. } => continue,
                        }
                    }
                    record.consumed = true;
                    record.identity = Some(identity.clone());
                    match self.storage.replace_if_version(&key, version, encode(&record)?).await? {
                        ConditionalOutcome::Applied => return Ok(authorize_id.to_owned()),
                        ConditionalOutcome::Changed { .. } => continue,
                    }
                }
                Observed::Absent { .. } => return Err(OAuthError::InvalidGrant),
            }
        }
        Err(OAuthError::Storage(StorageError::VersionConflict))
    }

    /// Polls a bot-mediated authorization by context id.
    ///
    /// Once the confirmer's identity is attached, the first poll mints the
    /// authorization code and wins it through a take-once CAS
    /// (`Ready { code }`); later polls report
    /// [`BotAuthorizationStatus::Consumed`]. The plaintext code exists only
    /// in the winning call's return value.
    pub async fn bot_authorization_result(
        &self,
        authorize_id: &str,
        now_unix: i64,
    ) -> Result<BotAuthorizationStatus, OAuthError> {
        let pending_key = self.key(format!("confirm-pending:{authorize_id}"))?;
        let Some(pending_bytes) = self.storage.get(&pending_key).await? else {
            return Ok(BotAuthorizationStatus::Unknown);
        };
        let pending: PendingAuthorize = decode(&pending_bytes)?;
        let lookup_key = self.key(format!("confirm-lookup:{authorize_id}"))?;
        let Some(hash_bytes) = self.storage.get(&lookup_key).await? else {
            return Ok(BotAuthorizationStatus::Pending);
        };
        let code_hash = String::from_utf8_lossy(&hash_bytes).into_owned();
        let key = self.key(format!("confirm:{code_hash}"))?;
        for _ in 0..16 {
            let (record, version) = match self.storage.observe(&key).await? {
                Observed::Present { value, version } => {
                    let record: ConfirmRecord = decode(&value)?;
                    (record, version)
                }
                Observed::Absent { .. } => return Ok(BotAuthorizationStatus::Unknown),
            };
            if record.expires_at_unix <= now_unix || record.locked {
                return Ok(BotAuthorizationStatus::Expired);
            }
            if record.code_taken {
                return Ok(BotAuthorizationStatus::Consumed);
            }
            let Some(identity) = &record.identity else {
                return Ok(BotAuthorizationStatus::Pending);
            };
            // Mint first (a loser's minted code is discarded unseen), then
            // claim the take-once slot: exactly one poller returns Ready.
            let authorize_req = AuthorizeRequest::from(&pending.req);
            let code = self
                .mint_authorization_code(&authorize_req, pending.scopes.clone(), identity, now_unix)
                .await?;
            let mut claimed = record.clone();
            claimed.code_taken = true;
            match self.storage.replace_if_version(&key, version, encode(&claimed)?).await? {
                ConditionalOutcome::Applied => {
                    return Ok(BotAuthorizationStatus::Ready { code });
                }
                ConditionalOutcome::Changed { .. } => continue,
            }
        }
        Err(OAuthError::Storage(StorageError::VersionConflict))
    }

    async fn family_record(&self, family_id: &str) -> Result<Option<FamilyRecord>, OAuthError> {
        let key = self.key(format!("fam:{family_id}"))?;
        self.get_record(&key).await
    }

    async fn revoke_family(&self, family_id: &str) -> Result<(), OAuthError> {
        let fam_key = self.key(format!("fam:{family_id}"))?;
        let mut hashes: Vec<String> = Vec::new();
        self.cas_loop(
            &fam_key,
            FamilyRecord { revoked: false, token_hashes: Vec::new(), expires_at_unix: 0 },
            |fam| {
                hashes = fam.token_hashes.clone();
                if fam.revoked {
                    false
                } else {
                    fam.revoked = true;
                    true
                }
            },
        )
        .await?;
        self.revoke_token_records(&hashes, false).await
    }

    async fn mint_token_pair(
        &self,
        client: &ClientRecord,
        identity: &AuthenticatedIdentity,
        scope: String,
        resource: Option<String>,
        family_id: String,
        now_unix: i64,
    ) -> Result<TokenPair, OAuthError> {
        self.mint_token_pair_with_hashes(MintParams {
            client,
            identity,
            scope,
            resource,
            family_id,
            access_token: random_token(32),
            refresh_token: if client.grant_types.iter().any(|g| g == "refresh_token") {
                Some(random_token(32))
            } else {
                None
            },
            now_unix,
        })
        .await
    }

    /// Authorization-code grant exchange (grant_type=authorization_code).
    pub async fn exchange_code(
        &self,
        req: CodeExchangeRequest,
        now_unix: i64,
    ) -> Result<TokenPair, OAuthError> {
        let client = self.load_client(&req.client_id).await?;
        self.authenticate_client(&client, req.client_secret.as_deref())?;
        if !client.grant_types.iter().any(|g| g == "authorization_code") {
            return Err(OAuthError::UnauthorizedClient);
        }
        let code_key = self.key(format!("code:{}", sha256_hex(req.code.as_bytes())))?;
        for _ in 0..4 {
            match self.storage.observe(&code_key).await? {
                Observed::Present { value, version } => {
                    let record: CodeRecord = decode(&value)?;
                    if record.used
                        || record.expires_at_unix <= now_unix
                        || record.client_id != req.client_id
                        || record.redirect_uri != req.redirect_uri
                    {
                        return Err(OAuthError::InvalidGrant);
                    }
                    if !verify_pkce(&req.code_verifier, &record.code_challenge) {
                        // Count verifier failures; the code dies after
                        // CODE_MAX_FAILED_ATTEMPTS so online guessing
                        // against a leaked code is bounded even without
                        // transport rate limiting.
                        let mut bumped = record.clone();
                        bumped.failed_attempts = bumped.failed_attempts.saturating_add(1);
                        if bumped.failed_attempts >= CODE_MAX_FAILED_ATTEMPTS {
                            bumped.used = true;
                        }
                        match self
                            .storage
                            .replace_if_version(&code_key, version, encode(&bumped)?)
                            .await?
                        {
                            ConditionalOutcome::Applied => return Err(OAuthError::InvalidGrant),
                            ConditionalOutcome::Changed { .. } => continue,
                        }
                    }
                    // Re-validate against the *current* client record:
                    // scopes/grants revoked after authorize must not mint.
                    let _ = self.check_scopes(&record.scope, &client.scopes)?;
                    let mut consumed = record.clone();
                    consumed.used = true;
                    match self
                        .storage
                        .replace_if_version(&code_key, version, encode(&consumed)?)
                        .await?
                    {
                        ConditionalOutcome::Applied => {
                            let identity = AuthenticatedIdentity {
                                provider: record.provider.clone(),
                                subject: record.subject.clone(),
                                display_name: record.display_name.clone(),
                                username: record.username.clone(),
                                auth_time_unix: now_unix,
                            };
                            let family_id = random_token(16);
                            return self
                                .mint_token_pair(
                                    &client,
                                    &identity,
                                    record.scope,
                                    record.resource,
                                    family_id,
                                    now_unix,
                                )
                                .await;
                        }
                        ConditionalOutcome::Changed { .. } => continue,
                    }
                }
                Observed::Absent { .. } => return Err(OAuthError::InvalidGrant),
            }
        }
        Err(OAuthError::Storage(StorageError::VersionConflict))
    }

    /// Refresh-token grant with rotation + reuse detection.
    ///
    /// The client must currently hold the `refresh_token` grant and the
    /// token's scope must still be within the client's registered scopes.
    /// Rotation is CAS-atomic with precomputed successor hashes. Reuse of
    /// a rotated token outside the grace window revokes the family; a
    /// reuse inside the grace window (concurrent retry / lost response)
    /// is a plain `invalid_grant`. Rotation also revokes the superseded
    /// access token, and no refresh can extend past the family's
    /// absolute expiry.
    ///
    /// Fault semantics at the mint boundary (pinned by fault-injection
    /// tests): if storing the successor pair fails after the rotation
    /// CAS committed, the rotation stands and the error propagates —
    /// the successor plaintext is unrecoverable by design (hashes
    /// only), so the client must re-authenticate. Retrying the old
    /// token inside the grace window is a plain `invalid_grant` (the
    /// family is not punished for a server-side fault); presenting it
    /// after the grace window is indistinguishable from replay and
    /// triggers reuse detection.
    pub async fn refresh(
        &self,
        req: RefreshRequest,
        now_unix: i64,
    ) -> Result<TokenPair, OAuthError> {
        let refresh_hash = sha256_hex(req.refresh_token.as_bytes());
        let key = self.key(format!("tok:{refresh_hash}"))?;
        for _ in 0..4 {
            let (record, version) = match self.storage.observe(&key).await? {
                Observed::Present { value, version } => {
                    let record: TokenRecord = decode(&value)?;
                    (record, version)
                }
                Observed::Absent { .. } => return Err(OAuthError::InvalidGrant),
            };
            if record.kind != TokenKind::Refresh || record.client_id != req.client_id {
                return Err(OAuthError::InvalidGrant);
            }
            let client = self.load_client(&req.client_id).await?;
            self.authenticate_client(&client, req.client_secret.as_deref())?;
            if !client.grant_types.iter().any(|g| g == "refresh_token") {
                return Err(OAuthError::UnauthorizedClient);
            }
            let scope = self.check_scopes(&record.scope, &client.scopes)?;
            // Missing family record = corruption/tamper: fail closed.
            let family =
                self.family_record(&record.family_id).await?.ok_or(OAuthError::InvalidGrant)?;
            if family.revoked || family.expires_at_unix <= now_unix {
                return Err(OAuthError::InvalidGrant);
            }
            if record.revoked {
                if record.replaced_by.is_some() {
                    let rotated_at = record.rotated_at_unix.unwrap_or(0);
                    let within_grace = record.rotated_at_unix.is_some()
                        && rotated_at <= now_unix
                        && now_unix.saturating_sub(rotated_at)
                            <= self.config.refresh_reuse_grace_seconds.max(0);
                    if within_grace {
                        // Benign concurrent retry: do not punish the
                        // winner's fresh tokens.
                        return Err(OAuthError::InvalidGrant);
                    }
                    self.revoke_family(&record.family_id).await?;
                    return Err(OAuthError::RefreshTokenReuse);
                }
                return Err(OAuthError::InvalidGrant);
            }
            if record.expires_at_unix <= now_unix {
                return Err(OAuthError::InvalidGrant);
            }
            // Pre-mint hashes so the CAS names its successor atomically.
            let new_access = random_token(32);
            let new_refresh = random_token(32);
            let new_refresh_hash = sha256_hex(new_refresh.as_bytes());
            let mut rotated = record.clone();
            rotated.revoked = true;
            rotated.replaced_by = Some(new_refresh_hash.clone());
            rotated.rotated_at_unix = Some(now_unix);
            // Rotation kills the superseded access tokens too
            // (documented semantics). Kill BEFORE the rotation CAS
            // (audit B8-D06): if a kill fails, the error propagates
            // and the rotation is aborted with the refresh token
            // still usable for retry, instead of silently leaving
            // superseded access tokens valid until expiry. The kill
            // is idempotent, so CAS retries re-running it are no-ops.
            self.revoke_family_access_tokens(&family.token_hashes).await?;
            match self.storage.replace_if_version(&key, version, encode(&rotated)?).await? {
                ConditionalOutcome::Applied => {
                    let identity = AuthenticatedIdentity {
                        provider: record.provider.clone(),
                        subject: record.subject.clone(),
                        display_name: record.display_name.clone(),
                        username: record.username.clone(),
                        auth_time_unix: now_unix,
                    };
                    return self
                        .mint_token_pair_with_hashes(MintParams {
                            client: &client,
                            identity: &identity,
                            scope,
                            resource: record.resource.clone(),
                            family_id: record.family_id.clone(),
                            access_token: new_access,
                            refresh_token: Some(new_refresh),
                            now_unix,
                        })
                        .await;
                }
                ConditionalOutcome::Changed { .. } => continue,
            }
        }
        Err(OAuthError::Storage(StorageError::VersionConflict))
    }

    /// Revokes superseded access tokens after rotation. Errors are
    /// propagated (first error wins) after attempting every hash —
    /// never swallowed (audit B8-D06).
    async fn revoke_family_access_tokens(&self, hashes: &[String]) -> Result<(), OAuthError> {
        self.revoke_token_records(hashes, true).await
    }

    /// Marks every listed token record revoked, attempting all hashes
    /// even when some fail and returning the first error afterwards.
    /// With `access_only`, non-access records are left untouched.
    async fn revoke_token_records(
        &self,
        hashes: &[String],
        access_only: bool,
    ) -> Result<(), OAuthError> {
        let mut first_error: Option<OAuthError> = None;
        for hash in hashes {
            let key = match self.key(format!("tok:{hash}")) {
                Ok(key) => key,
                Err(e) => {
                    first_error.get_or_insert(e);
                    continue;
                }
            };
            let res = self
                .cas_loop(&key, TokenRecord::placeholder(), |tok| {
                    if tok.revoked || (access_only && tok.kind != TokenKind::Access) {
                        false
                    } else {
                        tok.revoked = true;
                        true
                    }
                })
                .await;
            if let Err(e) = res {
                first_error.get_or_insert(e);
            }
        }
        match first_error {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    async fn mint_token_pair_with_hashes(
        &self,
        params: MintParams<'_>,
    ) -> Result<TokenPair, OAuthError> {
        let MintParams {
            client,
            identity,
            scope,
            resource,
            family_id,
            access_token,
            refresh_token,
            now_unix,
        } = params;
        // Resolve the family expiry first: new families get the absolute
        // cap; existing families keep theirs (a revoked/expired family
        // mints nothing).
        let family_expires = match self.family_record(&family_id).await? {
            Some(family) => {
                if family.revoked || family.expires_at_unix <= now_unix {
                    return Err(OAuthError::InvalidGrant);
                }
                family.expires_at_unix
            }
            None => now_unix.saturating_add(self.config.family_ttl_seconds),
        };
        let access_hash = sha256_hex(access_token.as_bytes());
        let access_expires =
            (now_unix.saturating_add(self.config.access_ttl_seconds)).min(family_expires);
        let base = TokenRecord {
            kind: TokenKind::Access,
            client_id: client.client_id.clone(),
            provider: identity.provider.clone(),
            subject: identity.subject.clone(),
            display_name: identity.display_name.clone(),
            username: identity.username.clone(),
            scope: scope.clone(),
            resource: resource.clone(),
            family_id: family_id.clone(),
            expires_at_unix: access_expires,
            revoked: false,
            replaced_by: None,
            rotated_at_unix: None,
        };
        let refresh_pair = refresh_token.map(|token| {
            let hash = sha256_hex(token.as_bytes());
            let mut record = base.clone();
            record.kind = TokenKind::Refresh;
            record.expires_at_unix =
                (now_unix.saturating_add(self.config.refresh_ttl_seconds)).min(family_expires);
            (token, hash, record)
        });
        let fam_key = self.key(format!("fam:{family_id}"))?;
        self.cas_loop(
            &fam_key,
            FamilyRecord {
                revoked: false,
                token_hashes: Vec::new(),
                expires_at_unix: family_expires,
            },
            |fam| {
                if fam.revoked {
                    return false;
                }
                fam.token_hashes.push(access_hash.clone());
                if let Some((_, hash, _)) = &refresh_pair {
                    fam.token_hashes.push(hash.clone());
                }
                true
            },
        )
        .await?;
        // Re-check after the append: a family revoked in between must not
        // hand out tokens (they would be unusable anyway, fail-closed).
        match self.family_record(&family_id).await? {
            Some(family) if !family.revoked && family.expires_at_unix > now_unix => {}
            _ => return Err(OAuthError::InvalidGrant),
        }
        let access_key = self.key(format!("tok:{access_hash}"))?;
        match self.storage.insert_if_absent(access_key, encode(&base)?).await? {
            InsertOutcome::Inserted => {}
            InsertOutcome::Existing { .. } => {
                return Err(OAuthError::Storage(StorageError::VersionConflict));
            }
        }
        let refresh_token = match refresh_pair {
            Some((token, hash, record)) => {
                let key = self.key(format!("tok:{hash}"))?;
                match self.storage.insert_if_absent(key, encode(&record)?).await? {
                    InsertOutcome::Inserted => {}
                    InsertOutcome::Existing { .. } => {
                        return Err(OAuthError::Storage(StorageError::VersionConflict));
                    }
                }
                Some(token)
            }
            None => None,
        };
        Ok(TokenPair {
            access_token,
            refresh_token,
            token_type: "Bearer",
            expires_in: (access_expires - now_unix).max(0),
            scope,
            resource,
        })
    }

    /// RFC 7009 revocation. Unknown tokens and client mismatches return
    /// Ok(()) without action (no existence oracle), per RFC 7009 §2.2.
    /// Revoking a refresh token also revokes its whole family; revoking an
    /// access token affects only that token.
    pub async fn revoke(&self, req: RevokeRequest, _now_unix: i64) -> Result<(), OAuthError> {
        let hash = sha256_hex(req.token.as_bytes());
        let key = self.key(format!("tok:{hash}"))?;
        let Some(record) = self.get_record::<TokenRecord>(&key).await? else {
            return Ok(());
        };
        if record.client_id != req.client_id {
            return Ok(());
        }
        // Unknown client: same silent Ok as every other failure here.
        let Ok(client) = self.load_client(&req.client_id).await else {
            return Ok(());
        };
        if self.authenticate_client(&client, req.client_secret.as_deref()).is_err() {
            return Ok(());
        }
        let (kind, family_id) = (record.kind, record.family_id.clone());
        self.cas_loop(&key, record, |tok| {
            if tok.revoked {
                false
            } else {
                tok.revoked = true;
                true
            }
        })
        .await?;
        if kind == TokenKind::Refresh {
            self.revoke_family(&family_id).await?;
        }
        Ok(())
    }

    /// Validates an access token for a resource server call.
    ///
    /// `resource` is the calling resource server's own identifier:
    /// - `Some(r)` requires the token to have been issued bound to exactly `r`
    ///   (an unbound token, or a different binding, is rejected);
    /// - `None` means "authentication-only endpoint" and accepts ONLY tokens
    ///   issued without a resource binding. Passing `None` for a bound-token
    ///   deployment is a programming error the type now makes explicit; there
    ///   is no empty-string escape hatch.
    ///
    /// `required_scope`: `Some(s)` requires scope `s` in the token grant
    /// (`Some("")` is rejected); `None` is authentication-only.
    pub async fn validate_access(
        &self,
        token: &str,
        required_scope: Option<&str>,
        resource: Option<&str>,
        now_unix: i64,
    ) -> Result<ValidatedAccess, OAuthError> {
        if resource == Some("") {
            return Err(OAuthError::InvalidGrant);
        }
        if required_scope == Some("") {
            return Err(OAuthError::InvalidScope);
        }
        let hash = sha256_hex(token.as_bytes());
        let key = self.key(format!("tok:{hash}"))?;
        let record: TokenRecord = self.get_record(&key).await?.ok_or(OAuthError::InvalidGrant)?;
        if record.kind != TokenKind::Access || record.revoked || record.expires_at_unix <= now_unix
        {
            return Err(OAuthError::InvalidGrant);
        }
        // Missing family record = corruption/tamper: fail closed.
        let family =
            self.family_record(&record.family_id).await?.ok_or(OAuthError::InvalidGrant)?;
        if family.revoked || family.expires_at_unix <= now_unix {
            return Err(OAuthError::InvalidGrant);
        }
        let audience_ok = match (resource, &record.resource) {
            (Some(want), Some(bound)) => want == bound.as_str(),
            (None, None) => true,
            _ => false,
        };
        if !audience_ok {
            return Err(OAuthError::InvalidGrant);
        }
        if let Some(required) = required_scope {
            if !crate::identity::scope_allows(&record.scope, required) {
                return Err(OAuthError::InvalidScope);
            }
        }
        Ok(ValidatedAccess {
            principal: Principal {
                id: crate::identity::PrincipalId::new(record.provider, record.subject),
                display_name: record.display_name,
                username: record.username,
            },
            scope: record.scope,
            resource: record.resource,
            expires_at_unix: record.expires_at_unix,
        })
    }

    /// RFC 8414 authorization-server metadata.
    pub fn discovery_metadata(&self) -> serde_json::Value {
        let mut auth_methods = vec!["client_secret_post"];
        if self.config.allow_public_clients {
            auth_methods.push("none");
        }
        serde_json::json!({
            "issuer": self.config.issuer,
            "authorization_endpoint": format!("{}/authorize", self.config.issuer.trim_end_matches('/')),
            "token_endpoint": format!("{}/token", self.config.issuer.trim_end_matches('/')),
            "revocation_endpoint": format!("{}/revoke", self.config.issuer.trim_end_matches('/')),
            "registration_endpoint": format!("{}/register", self.config.issuer.trim_end_matches('/')),
            "response_types_supported": ["code"],
            "grant_types_supported": ["authorization_code", "refresh_token"],
            "token_endpoint_auth_methods_supported": auth_methods,
            "code_challenge_methods_supported": ["S256"],
            "scopes_supported": self.config.supported_scopes,
        })
    }

    /// RFC 9728 protected-resource metadata for one resource identifier.
    pub fn protected_resource_metadata(&self, resource: &str) -> serde_json::Value {
        serde_json::json!({
            "resource": resource,
            "authorization_servers": [self.config.issuer],
            "scopes_supported": self.config.supported_scopes,
            "bearer_methods_supported": ["header"],
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct PendingAuthorize {
    req: AuthorizeRequestStored,
    scopes: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct AuthorizeRequestStored {
    client_id: String,
    redirect_uri: String,
    scope: String,
    state: Option<String>,
    code_challenge: String,
    code_challenge_method: String,
    resource: Option<String>,
}

impl From<AuthorizeRequest> for AuthorizeRequestStored {
    fn from(req: AuthorizeRequest) -> Self {
        Self {
            client_id: req.client_id,
            redirect_uri: req.redirect_uri,
            scope: req.scope,
            state: req.state,
            code_challenge: req.code_challenge,
            code_challenge_method: req.code_challenge_method,
            resource: req.resource,
        }
    }
}

impl From<&AuthorizeRequestStored> for AuthorizeRequest {
    fn from(req: &AuthorizeRequestStored) -> Self {
        Self {
            client_id: req.client_id.clone(),
            redirect_uri: req.redirect_uri.clone(),
            scope: req.scope.clone(),
            state: req.state.clone(),
            code_challenge: req.code_challenge.clone(),
            code_challenge_method: req.code_challenge_method.clone(),
            resource: req.resource.clone(),
        }
    }
}

/// Started bot-mediated authorization (browser side polls by `authorize_id`).
#[derive(Clone, PartialEq, Eq)]
pub struct BotAuthorizationStarted {
    pub confirmation_code: String,
    pub authorize_id: String,
}

impl std::fmt::Debug for BotAuthorizationStarted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BotAuthorizationStarted")
            .field("confirmation_code", &"<redacted>")
            .field("authorize_id", &self.authorize_id)
            .finish()
    }
}

#[derive(Clone)]
pub struct CodeExchangeRequest {
    pub code: String,
    pub redirect_uri: String,
    pub code_verifier: String,
    pub client_id: String,
    pub client_secret: Option<String>,
}

#[derive(Clone)]
pub struct RefreshRequest {
    pub refresh_token: String,
    pub client_id: String,
    pub client_secret: Option<String>,
}

#[derive(Clone)]
pub struct RevokeRequest {
    pub token: String,
    pub client_id: String,
    pub client_secret: Option<String>,
}

impl std::fmt::Debug for CodeExchangeRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodeExchangeRequest")
            .field("redirect_uri", &self.redirect_uri)
            .field("client_id", &self.client_id)
            .field("has_client_secret", &self.client_secret.is_some())
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for RefreshRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RefreshRequest")
            .field("client_id", &self.client_id)
            .field("has_client_secret", &self.client_secret.is_some())
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for RevokeRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RevokeRequest")
            .field("client_id", &self.client_id)
            .field("has_client_secret", &self.client_secret.is_some())
            .finish_non_exhaustive()
    }
}

/// Wrong confirmation codes tolerated before the bot flow locks.
pub const BOT_CONFIRM_MAX_ATTEMPTS: u32 = 5;

/// Failed PKCE verifications tolerated before a code is invalidated.
pub const CODE_MAX_FAILED_ATTEMPTS: u32 = 3;

/// 10-character confirmation code (50 bits) from an unambiguous alphabet.
fn confirmation_code() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    (0..10)
        .map(|_| {
            let idx = (rand::random::<u8>() as usize) % ALPHABET.len();
            ALPHABET[idx] as char
        })
        .collect()
}

impl TokenRecord {
    fn placeholder() -> Self {
        Self {
            kind: TokenKind::Access,
            client_id: String::new(),
            provider: String::new(),
            subject: String::new(),
            display_name: None,
            username: None,
            scope: String::new(),
            resource: None,
            family_id: String::new(),
            expires_at_unix: 0,
            revoked: true,
            replaced_by: None,
            rotated_at_unix: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::AuthenticatedIdentity;
    use teloxide_storage::v2::{Capabilities, InMemKvStorage, Scope, Version};

    fn server() -> OAuthServer<InMemKvStorage> {
        OAuthServer::new(
            InMemKvStorage::new(),
            Scope::new("oauth-test").unwrap(),
            OAuthConfig {
                issuer: "https://auth.example.com".to_owned(),
                supported_scopes: vec!["read".to_owned(), "write".to_owned()],
                ..Default::default()
            },
        )
    }

    fn pkce(verifier: &str) -> String {
        use base64::Engine as _;
        let digest = Sha256::digest(verifier.as_bytes());
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest)
    }

    async fn registered(srv: &OAuthServer<InMemKvStorage>) -> RegisteredClient {
        srv.register_client(
            RegisterClientRequest {
                redirect_uris: vec!["https://app.example.com/cb".to_owned()],
                grant_types: vec!["authorization_code".to_owned(), "refresh_token".to_owned()],
                scopes: "read write".to_owned(),
                confidential: true,
            },
            1_700_000_000,
        )
        .await
        .unwrap()
    }

    fn identity() -> AuthenticatedIdentity {
        AuthenticatedIdentity {
            provider: "telegram-widget".to_owned(),
            subject: "42".to_owned(),
            display_name: Some("Ada".to_owned()),
            username: Some("ada".to_owned()),
            auth_time_unix: 1_700_000_000,
        }
    }

    #[tokio::test]
    async fn full_code_flow_with_rotation_and_reuse_detection() {
        let srv = server();
        let client = registered(&srv).await;
        let secret = client.client_secret.clone().unwrap();
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let code = srv
            .authorize(
                AuthorizeRequest {
                    client_id: client.client_id.clone(),
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    scope: "read".to_owned(),
                    state: Some("xyz".to_owned()),
                    code_challenge: pkce(verifier),
                    code_challenge_method: "S256".to_owned(),
                    resource: Some("mcp".to_owned()),
                },
                &identity(),
                1_700_000_000,
            )
            .await
            .unwrap();

        // Wrong verifier fails and does not consume the code.
        let wrong = srv
            .exchange_code(
                CodeExchangeRequest {
                    code: code.clone(),
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    code_verifier: "wrong-verifier-wrong-verifier-wrong-verifier-12".to_owned(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret.clone()),
                },
                1_700_000_100,
            )
            .await;
        assert!(matches!(wrong, Err(OAuthError::InvalidGrant)));

        let pair = srv
            .exchange_code(
                CodeExchangeRequest {
                    code: code.clone(),
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    code_verifier: verifier.to_owned(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret.clone()),
                },
                1_700_000_100,
            )
            .await
            .unwrap();
        // Code is single-use.
        let replay = srv
            .exchange_code(
                CodeExchangeRequest {
                    code,
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    code_verifier: verifier.to_owned(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret.clone()),
                },
                1_700_000_100,
            )
            .await;
        assert!(matches!(replay, Err(OAuthError::InvalidGrant)));

        // Resource-bound validation.
        let ok = srv
            .validate_access(&pair.access_token, Some("read"), Some("mcp"), 1_700_000_200)
            .await
            .unwrap();
        assert_eq!(ok.principal.id.subject, "42");
        assert!(matches!(
            srv.validate_access(&pair.access_token, Some("read"), Some("other"), 1_700_000_200)
                .await,
            Err(OAuthError::InvalidGrant)
        ));
        // None only accepts unbound tokens: the audience check cannot be
        // silently skipped for a resource-bound token.
        assert!(matches!(
            srv.validate_access(&pair.access_token, Some("read"), None, 1_700_000_200).await,
            Err(OAuthError::InvalidGrant)
        ));
        assert!(matches!(
            srv.validate_access(&pair.access_token, Some("read"), Some(""), 1_700_000_200).await,
            Err(OAuthError::InvalidGrant)
        ));
        assert!(matches!(
            srv.validate_access(&pair.access_token, Some("write"), Some("mcp"), 1_700_000_200)
                .await,
            Err(OAuthError::InvalidScope)
        ));

        // Rotation works; the superseded access token dies with it.
        let pair2 = srv
            .refresh(
                RefreshRequest {
                    refresh_token: pair.refresh_token.clone().unwrap(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret.clone()),
                },
                1_700_000_300,
            )
            .await
            .unwrap();
        assert!(matches!(
            srv.validate_access(&pair.access_token, Some("read"), Some("mcp"), 1_700_000_310).await,
            Err(OAuthError::InvalidGrant)
        ));
        // Re-presenting the rotated token inside the grace window is a
        // benign concurrent retry: plain invalid_grant, family survives.
        let grace = srv
            .refresh(
                RefreshRequest {
                    refresh_token: pair.refresh_token.clone().unwrap(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret.clone()),
                },
                1_700_000_310,
            )
            .await;
        assert!(matches!(grace, Err(OAuthError::InvalidGrant)));
        assert!(srv
            .validate_access(&pair2.access_token, Some("read"), Some("mcp"), 1_700_000_320)
            .await
            .is_ok());
        // After the grace window the same presentation is reuse theft:
        // the family (including pair2) is revoked.
        let reuse = srv
            .refresh(
                RefreshRequest {
                    refresh_token: pair.refresh_token.clone().unwrap(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret.clone()),
                },
                1_700_000_400,
            )
            .await;
        assert!(matches!(reuse, Err(OAuthError::RefreshTokenReuse)));
        assert!(matches!(
            srv.validate_access(&pair2.access_token, Some("read"), Some("mcp"), 1_700_000_500)
                .await,
            Err(OAuthError::InvalidGrant)
        ));
    }

    #[tokio::test]
    async fn registration_rejects_non_loopback_http_redirect() {
        let srv = server();
        let err = srv
            .register_client(
                RegisterClientRequest {
                    redirect_uris: vec!["http://evil.example.com/cb".to_owned()],
                    grant_types: vec!["authorization_code".to_owned()],
                    scopes: "read".to_owned(),
                    confidential: true,
                },
                1_700_000_000,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, OAuthError::InvalidRequest(_)));
        // Loopback http is accepted.
        let ok = srv
            .register_client(
                RegisterClientRequest {
                    redirect_uris: vec!["http://127.0.0.1:8080/cb".to_owned()],
                    grant_types: vec!["authorization_code".to_owned()],
                    scopes: "read".to_owned(),
                    confidential: true,
                },
                1_700_000_000,
            )
            .await;
        assert!(ok.is_ok());
        // IPv6 loopback http is accepted too.
        let v6 = srv
            .register_client(
                RegisterClientRequest {
                    redirect_uris: vec!["http://[::1]:8080/cb".to_owned()],
                    grant_types: vec!["authorization_code".to_owned()],
                    scopes: "read".to_owned(),
                    confidential: true,
                },
                1_700_000_000,
            )
            .await;
        assert!(v6.is_ok());
        // Fragments are rejected even when empty.
        let frag = srv
            .register_client(
                RegisterClientRequest {
                    redirect_uris: vec!["https://app.example.com/cb#".to_owned()],
                    grant_types: vec!["authorization_code".to_owned()],
                    scopes: "read".to_owned(),
                    confidential: true,
                },
                1_700_000_000,
            )
            .await;
        assert!(matches!(frag, Err(OAuthError::InvalidRequest(_))));
    }

    #[tokio::test]
    async fn bot_confirmation_flow_mints_code_once() {
        let srv = server();
        let client = registered(&srv).await;
        let secret = client.client_secret.clone().unwrap();
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let started = srv
            .begin_bot_authorization(
                AuthorizeRequest {
                    client_id: client.client_id.clone(),
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    scope: "read".to_owned(),
                    state: None,
                    code_challenge: pkce(verifier),
                    code_challenge_method: "S256".to_owned(),
                    resource: Some("mcp".to_owned()),
                },
                1_700_000_000,
            )
            .await
            .unwrap();
        assert_eq!(
            srv.bot_authorization_result(&started.authorize_id, 1_700_000_010).await.unwrap(),
            BotAuthorizationStatus::Pending
        );
        // Wrong code cannot confirm (and counts an attempt).
        assert!(srv
            .confirm_bot_authorization(
                &started.authorize_id,
                "ZZZZZZZZZZ",
                identity(),
                1_700_000_010
            )
            .await
            .is_err());
        let authorize_id = srv
            .confirm_bot_authorization(
                &started.authorize_id,
                &started.confirmation_code,
                identity(),
                1_700_000_020,
            )
            .await
            .unwrap();
        assert_eq!(authorize_id, started.authorize_id);
        // Second confirm of the same code fails (consumed).
        assert!(srv
            .confirm_bot_authorization(
                &started.authorize_id,
                &started.confirmation_code,
                identity(),
                1_700_000_030,
            )
            .await
            .is_err());

        let status =
            srv.bot_authorization_result(&started.authorize_id, 1_700_000_040).await.unwrap();
        let BotAuthorizationStatus::Ready { code } = status else {
            panic!("expected Ready, got {status:?}");
        };
        // Take-once: second poll reports Consumed, never a second code.
        assert_eq!(
            srv.bot_authorization_result(&started.authorize_id, 1_700_000_050).await.unwrap(),
            BotAuthorizationStatus::Consumed
        );
        // The minted code exchanges normally.
        let pair = srv
            .exchange_code(
                CodeExchangeRequest {
                    code,
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    code_verifier: verifier.to_owned(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret),
                },
                1_700_000_060,
            )
            .await
            .unwrap();
        assert!(!pair.access_token.is_empty());
    }

    #[tokio::test]
    async fn bot_confirmation_locks_after_max_bad_codes() {
        let srv = server();
        let client = registered(&srv).await;
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let started = srv
            .begin_bot_authorization(
                AuthorizeRequest {
                    client_id: client.client_id.clone(),
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    scope: "read".to_owned(),
                    state: None,
                    code_challenge: pkce(verifier),
                    code_challenge_method: "S256".to_owned(),
                    resource: None,
                },
                1_700_000_000,
            )
            .await
            .unwrap();
        for _ in 0..BOT_CONFIRM_MAX_ATTEMPTS {
            assert!(srv
                .confirm_bot_authorization(
                    &started.authorize_id,
                    "AAAAAAAAAA",
                    identity(),
                    1_700_000_010,
                )
                .await
                .is_err());
        }
        // Locked: even the correct code no longer confirms.
        assert!(srv
            .confirm_bot_authorization(
                &started.authorize_id,
                &started.confirmation_code,
                identity(),
                1_700_000_020,
            )
            .await
            .is_err());
        assert_eq!(
            srv.bot_authorization_result(&started.authorize_id, 1_700_000_030).await.unwrap(),
            BotAuthorizationStatus::Expired
        );
    }

    #[tokio::test]
    async fn code_only_client_gets_no_refresh_token() {
        let srv = server();
        let client = srv
            .register_client(
                RegisterClientRequest {
                    redirect_uris: vec!["https://app.example.com/cb".to_owned()],
                    grant_types: vec!["authorization_code".to_owned()],
                    scopes: "read".to_owned(),
                    confidential: true,
                },
                1_700_000_000,
            )
            .await
            .unwrap();
        let secret = client.client_secret.clone().unwrap();
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let code = srv
            .authorize(
                AuthorizeRequest {
                    client_id: client.client_id.clone(),
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    scope: "read".to_owned(),
                    state: None,
                    code_challenge: pkce(verifier),
                    code_challenge_method: "S256".to_owned(),
                    resource: None,
                },
                &identity(),
                1_700_000_000,
            )
            .await
            .unwrap();
        let pair = srv
            .exchange_code(
                CodeExchangeRequest {
                    code,
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    code_verifier: verifier.to_owned(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret),
                },
                1_700_000_060,
            )
            .await
            .unwrap();
        assert!(pair.refresh_token.is_none(), "code-only client must not receive a refresh token");
        // Unbound token: None audience accepts, Some audience rejects.
        assert!(srv
            .validate_access(&pair.access_token, Some("read"), None, 1_700_000_070)
            .await
            .is_ok());
        assert!(matches!(
            srv.validate_access(&pair.access_token, Some("read"), Some("mcp"), 1_700_000_070).await,
            Err(OAuthError::InvalidGrant)
        ));
    }

    #[tokio::test]
    async fn authorize_rejects_empty_resource() {
        let srv = server();
        let client = registered(&srv).await;
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let err = srv
            .authorize(
                AuthorizeRequest {
                    client_id: client.client_id.clone(),
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    scope: "read".to_owned(),
                    state: None,
                    code_challenge: pkce(verifier),
                    code_challenge_method: "S256".to_owned(),
                    resource: Some(String::new()),
                },
                &identity(),
                1_700_000_000,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, OAuthError::InvalidRequest(_)));
    }

    #[test]
    fn secret_bearing_debug_output_is_redacted() {
        let started = BotAuthorizationStarted {
            confirmation_code: "LIVECODE42".to_owned(),
            authorize_id: "ctx-1".to_owned(),
        };
        let dbg = format!("{started:?}");
        assert!(!dbg.contains("LIVECODE42"), "confirmation code leaked: {dbg}");
        assert!(dbg.contains("redacted"), "expected redacted placeholder: {dbg}");
        let dbg =
            format!("{:?}", BotAuthorizationStatus::Ready { code: "LIVEAUTHCODE".to_owned() });
        assert!(!dbg.contains("LIVEAUTHCODE"), "auth code leaked: {dbg}");
        assert!(dbg.contains("redacted"), "expected redacted placeholder: {dbg}");
        let pair = TokenPair {
            access_token: "LIVEACCESS".to_owned(),
            refresh_token: Some("LIVEREFRESH".to_owned()),
            token_type: "Bearer",
            expires_in: 1,
            scope: "read".to_owned(),
            resource: None,
        };
        let dbg = format!("{pair:?}");
        assert!(!dbg.contains("LIVEACCESS") && !dbg.contains("LIVEREFRESH"), "{dbg}");
        assert!(dbg.contains("has_access_token"), "expected structured debug: {dbg}");
        let req = AuthorizeRequest {
            client_id: "c1".to_owned(),
            redirect_uri: "https://app.example.com/cb".to_owned(),
            scope: "read".to_owned(),
            state: Some("LIVESTATE".to_owned()),
            code_challenge: "chal".to_owned(),
            code_challenge_method: "S256".to_owned(),
            resource: None,
        };
        let dbg = format!("{req:?}");
        assert!(!dbg.contains("LIVESTATE"), "state leaked: {dbg}");
        assert!(dbg.contains("has_state"), "expected structured debug: {dbg}");
        let req = CodeExchangeRequest {
            code: "LIVECODE".to_owned(),
            redirect_uri: "https://app.example.com/cb".to_owned(),
            code_verifier: "LIVEVERIFIER".to_owned(),
            client_id: "c1".to_owned(),
            client_secret: Some("LIVESECRET".to_owned()),
        };
        let dbg = format!("{req:?}");
        assert!(
            !dbg.contains("LIVECODE")
                && !dbg.contains("LIVEVERIFIER")
                && !dbg.contains("LIVESECRET"),
            "{dbg}"
        );
        assert!(dbg.contains("has_client_secret"), "expected structured debug: {dbg}");
        let req = RefreshRequest {
            refresh_token: "LIVEREFRESH".to_owned(),
            client_id: "c1".to_owned(),
            client_secret: Some("LIVESECRET".to_owned()),
        };
        let dbg = format!("{req:?}");
        assert!(!dbg.contains("LIVEREFRESH") && !dbg.contains("LIVESECRET"), "{dbg}");
        assert!(dbg.contains("has_client_secret"), "expected structured debug: {dbg}");
        let req = RevokeRequest {
            token: "LIVETOKEN".to_owned(),
            client_id: "c1".to_owned(),
            client_secret: Some("LIVESECRET".to_owned()),
        };
        let dbg = format!("{req:?}");
        assert!(!dbg.contains("LIVETOKEN") && !dbg.contains("LIVESECRET"), "{dbg}");
        assert!(dbg.contains("has_client_secret"), "expected structured debug: {dbg}");
    }

    fn authorize_req(client_id: &str, verifier: &str, resource: Option<&str>) -> AuthorizeRequest {
        AuthorizeRequest {
            client_id: client_id.to_owned(),
            redirect_uri: "https://app.example.com/cb".to_owned(),
            scope: "read".to_owned(),
            state: None,
            code_challenge: pkce(verifier),
            code_challenge_method: "S256".to_owned(),
            resource: resource.map(ToOwned::to_owned),
        }
    }

    #[tokio::test]
    async fn wrong_or_missing_client_secret_fails_exchange_without_consuming() {
        let srv = server();
        let client = registered(&srv).await;
        let secret = client.client_secret.clone().unwrap();
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let code = srv
            .authorize(
                authorize_req(&client.client_id, verifier, Some("mcp")),
                &identity(),
                1_700_000_000,
            )
            .await
            .unwrap();
        let exchange = |secret: Option<String>| CodeExchangeRequest {
            code: code.clone(),
            redirect_uri: "https://app.example.com/cb".to_owned(),
            code_verifier: verifier.to_owned(),
            client_id: client.client_id.clone(),
            client_secret: secret,
        };
        let err = srv
            .exchange_code(exchange(Some("wrong-secret".to_owned())), 1_700_000_010)
            .await
            .unwrap_err();
        assert!(matches!(err, OAuthError::InvalidClient), "{err:?}");
        let err = srv.exchange_code(exchange(None), 1_700_000_020).await.unwrap_err();
        assert!(matches!(err, OAuthError::InvalidClient), "{err:?}");
        // Auth failures happen before code lookup: the code is unconsumed.
        let pair = srv.exchange_code(exchange(Some(secret)), 1_700_000_030).await.unwrap();
        assert!(!pair.access_token.is_empty());
    }

    #[tokio::test]
    async fn exchange_rejects_expired_wrong_redirect_and_wrong_client() {
        let srv = server();
        let client = registered(&srv).await;
        let secret = client.client_secret.clone().unwrap();
        let other = registered(&srv).await;
        let other_secret = other.client_secret.clone().unwrap();
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let code = srv
            .authorize(authorize_req(&client.client_id, verifier, None), &identity(), 1_700_000_000)
            .await
            .unwrap();
        // Wrong redirect_uri.
        let err = srv
            .exchange_code(
                CodeExchangeRequest {
                    code: code.clone(),
                    redirect_uri: "https://app.example.com/other".to_owned(),
                    code_verifier: verifier.to_owned(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret.clone()),
                },
                1_700_000_010,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, OAuthError::InvalidGrant), "{err:?}");
        // Another (authenticated) client presents the code.
        let err = srv
            .exchange_code(
                CodeExchangeRequest {
                    code: code.clone(),
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    code_verifier: verifier.to_owned(),
                    client_id: other.client_id.clone(),
                    client_secret: Some(other_secret),
                },
                1_700_000_020,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, OAuthError::InvalidGrant), "{err:?}");
        // Expired (code_ttl is 600s): even the rightful client is too late.
        let err = srv
            .exchange_code(
                CodeExchangeRequest {
                    code,
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    code_verifier: verifier.to_owned(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret),
                },
                1_700_000_601,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, OAuthError::InvalidGrant), "{err:?}");
    }

    #[tokio::test]
    async fn revoke_access_token_and_refresh_family_revocation() {
        let srv = server();
        let client = registered(&srv).await;
        let secret = client.client_secret.clone().unwrap();
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let code = srv
            .authorize(
                authorize_req(&client.client_id, verifier, Some("mcp")),
                &identity(),
                1_700_000_000,
            )
            .await
            .unwrap();
        let pair = srv
            .exchange_code(
                CodeExchangeRequest {
                    code,
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    code_verifier: verifier.to_owned(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret.clone()),
                },
                1_700_000_010,
            )
            .await
            .unwrap();
        // Unknown token: silent Ok (RFC 7009, no existence oracle).
        srv.revoke(
            RevokeRequest {
                token: "no-such-token".to_owned(),
                client_id: client.client_id.clone(),
                client_secret: Some(secret.clone()),
            },
            1_700_000_020,
        )
        .await
        .unwrap();
        // Wrong client: silent Ok, token still valid.
        srv.revoke(
            RevokeRequest {
                token: pair.access_token.clone(),
                client_id: "someone-else".to_owned(),
                client_secret: Some(secret.clone()),
            },
            1_700_000_020,
        )
        .await
        .unwrap();
        assert!(srv
            .validate_access(&pair.access_token, Some("read"), Some("mcp"), 1_700_000_030)
            .await
            .is_ok());
        // Rightful revoke of the access token kills only it.
        srv.revoke(
            RevokeRequest {
                token: pair.access_token.clone(),
                client_id: client.client_id.clone(),
                client_secret: Some(secret.clone()),
            },
            1_700_000_040,
        )
        .await
        .unwrap();
        assert!(matches!(
            srv.validate_access(&pair.access_token, Some("read"), Some("mcp"), 1_700_000_050).await,
            Err(OAuthError::InvalidGrant)
        ));
        // Revoking the refresh token revokes the whole family.
        let pair2 = srv
            .refresh(
                RefreshRequest {
                    refresh_token: pair.refresh_token.clone().unwrap(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret.clone()),
                },
                1_700_000_060,
            )
            .await
            .unwrap();
        srv.revoke(
            RevokeRequest {
                token: pair2.refresh_token.clone().unwrap(),
                client_id: client.client_id.clone(),
                client_secret: Some(secret.clone()),
            },
            1_700_000_070,
        )
        .await
        .unwrap();
        assert!(matches!(
            srv.validate_access(&pair2.access_token, Some("read"), Some("mcp"), 1_700_000_080)
                .await,
            Err(OAuthError::InvalidGrant)
        ));
        assert!(matches!(
            srv.refresh(
                RefreshRequest {
                    refresh_token: pair2.refresh_token.unwrap(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret),
                },
                1_700_000_090,
            )
            .await,
            Err(OAuthError::InvalidGrant)
        ));
    }

    #[tokio::test]
    async fn refresh_token_is_not_an_access_token_and_rotation_keeps_new_refresh() {
        let srv = server();
        let client = registered(&srv).await;
        let secret = client.client_secret.clone().unwrap();
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let code = srv
            .authorize(
                authorize_req(&client.client_id, verifier, Some("mcp")),
                &identity(),
                1_700_000_000,
            )
            .await
            .unwrap();
        let pair = srv
            .exchange_code(
                CodeExchangeRequest {
                    code,
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    code_verifier: verifier.to_owned(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret.clone()),
                },
                1_700_000_010,
            )
            .await
            .unwrap();
        assert_eq!(pair.expires_in, 28_800);
        let refresh = pair.refresh_token.clone().unwrap();
        assert!(matches!(
            srv.validate_access(&refresh, Some("read"), Some("mcp"), 1_700_000_020).await,
            Err(OAuthError::InvalidGrant)
        ));
        // Rotation revokes only access tokens: the successor refresh works.
        let pair2 = srv
            .refresh(
                RefreshRequest {
                    refresh_token: refresh,
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret.clone()),
                },
                1_700_000_030,
            )
            .await
            .unwrap();
        let pair3 = srv
            .refresh(
                RefreshRequest {
                    refresh_token: pair2.refresh_token.unwrap(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret),
                },
                1_700_000_040,
            )
            .await
            .unwrap();
        assert!(!pair3.access_token.is_empty());
    }

    #[tokio::test]
    async fn refresh_respects_token_and_family_expiry() {
        let mk = |refresh_ttl: i64, family_ttl: i64| {
            OAuthServer::new(
                InMemKvStorage::new(),
                Scope::new("oauth-test").unwrap(),
                OAuthConfig {
                    issuer: "https://auth.example.com".to_owned(),
                    supported_scopes: vec!["read".to_owned(), "write".to_owned()],
                    refresh_ttl_seconds: refresh_ttl,
                    family_ttl_seconds: family_ttl,
                    ..Default::default()
                },
            )
        };
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        // Token expiry: refresh_ttl 10s.
        let srv = mk(10, 90 * 86_400);
        let client = registered(&srv).await;
        let secret = client.client_secret.clone().unwrap();
        let code = srv
            .authorize(authorize_req(&client.client_id, verifier, None), &identity(), 1_700_000_000)
            .await
            .unwrap();
        let pair = srv
            .exchange_code(
                CodeExchangeRequest {
                    code,
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    code_verifier: verifier.to_owned(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret.clone()),
                },
                1_700_000_000,
            )
            .await
            .unwrap();
        let err = srv
            .refresh(
                RefreshRequest {
                    refresh_token: pair.refresh_token.unwrap(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret),
                },
                1_700_000_011,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, OAuthError::InvalidGrant), "{err:?}");
        // Family expiry caps sliding renewal even with a long refresh ttl.
        let srv = mk(10_000, 100);
        let client = registered(&srv).await;
        let secret = client.client_secret.clone().unwrap();
        let code = srv
            .authorize(authorize_req(&client.client_id, verifier, None), &identity(), 1_700_000_000)
            .await
            .unwrap();
        let pair = srv
            .exchange_code(
                CodeExchangeRequest {
                    code,
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    code_verifier: verifier.to_owned(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret.clone()),
                },
                1_700_000_000,
            )
            .await
            .unwrap();
        let pair2 = srv
            .refresh(
                RefreshRequest {
                    refresh_token: pair.refresh_token.unwrap(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret.clone()),
                },
                1_700_000_050,
            )
            .await
            .unwrap();
        let err = srv
            .refresh(
                RefreshRequest {
                    refresh_token: pair2.refresh_token.unwrap(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret),
                },
                1_700_000_101,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, OAuthError::InvalidGrant), "{err:?}");
    }

    #[tokio::test]
    async fn registration_redirect_uri_count_bounds() {
        let srv = server();
        let uris: Vec<String> = (0..16).map(|i| format!("https://app{i}.example.com/cb")).collect();
        let ok = srv
            .register_client(
                RegisterClientRequest {
                    redirect_uris: uris.clone(),
                    grant_types: vec!["authorization_code".to_owned()],
                    scopes: "read".to_owned(),
                    confidential: true,
                },
                1_700_000_000,
            )
            .await;
        assert!(ok.is_ok());
        let mut seventeen = uris;
        seventeen.push("https://app16.example.com/cb".to_owned());
        let err = srv
            .register_client(
                RegisterClientRequest {
                    redirect_uris: seventeen,
                    grant_types: vec!["authorization_code".to_owned()],
                    scopes: "read".to_owned(),
                    confidential: true,
                },
                1_700_000_000,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, OAuthError::InvalidRequest(_)), "{err:?}");
        let err = srv
            .register_client(
                RegisterClientRequest {
                    redirect_uris: Vec::new(),
                    grant_types: vec!["authorization_code".to_owned()],
                    scopes: "read".to_owned(),
                    confidential: true,
                },
                1_700_000_000,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, OAuthError::InvalidRequest(_)), "{err:?}");
    }

    #[tokio::test]
    async fn public_registration_denied_when_server_disallows() {
        let srv = server(); // allow_public_clients = false (default)
        let err = srv
            .register_client(
                RegisterClientRequest {
                    redirect_uris: vec!["https://app.example.com/cb".to_owned()],
                    grant_types: vec!["authorization_code".to_owned()],
                    scopes: "read".to_owned(),
                    confidential: false,
                },
                1_700_000_000,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, OAuthError::InvalidRequest(_)), "{err:?}");
    }

    #[tokio::test]
    async fn refresh_denied_after_grant_removed_from_client_record() {
        let backend = InMemKvStorage::new();
        let srv = OAuthServer::new(
            backend.clone(),
            Scope::new("oauth-test").unwrap(),
            OAuthConfig {
                issuer: "https://auth.example.com".to_owned(),
                supported_scopes: vec!["read".to_owned(), "write".to_owned()],
                ..Default::default()
            },
        );
        let client = registered(&srv).await;
        let secret = client.client_secret.clone().unwrap();
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let code = srv
            .authorize(authorize_req(&client.client_id, verifier, None), &identity(), 1_700_000_000)
            .await
            .unwrap();
        let pair = srv
            .exchange_code(
                CodeExchangeRequest {
                    code,
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    code_verifier: verifier.to_owned(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret.clone()),
                },
                1_700_000_010,
            )
            .await
            .unwrap();
        // Access token presented as a refresh token: kind check rejects.
        let err = srv
            .refresh(
                RefreshRequest {
                    refresh_token: pair.access_token.clone(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret.clone()),
                },
                1_700_000_020,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, OAuthError::InvalidGrant), "{err:?}");
        // Operator removes the refresh grant from the stored client.
        let client_key = ScopedKey::new(
            Scope::new("oauth-test").unwrap(),
            format!("client:{}", client.client_id),
        )
        .unwrap();
        let raw = backend.get(&client_key).await.unwrap().unwrap();
        let mut record: ClientRecord = decode(&raw).unwrap();
        record.grant_types = vec!["authorization_code".to_owned()];
        backend.put(client_key, encode(&record).unwrap()).await.unwrap();
        let err = srv
            .refresh(
                RefreshRequest {
                    refresh_token: pair.refresh_token.unwrap(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret),
                },
                1_700_000_030,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, OAuthError::UnauthorizedClient), "{err:?}");
    }

    #[test]
    fn oauth_config_validate_boundaries() {
        let base = OAuthConfig {
            issuer: "https://auth.example.com".to_owned(),
            supported_scopes: vec!["read".to_owned(), "write".to_owned()],
            ..Default::default()
        };
        assert!(base.validate().is_ok());
        let mut c = base.clone();
        c.refresh_reuse_grace_seconds = 3600;
        assert!(c.validate().is_ok());
        c.refresh_reuse_grace_seconds = 3601;
        assert!(c.validate().is_err());
        for zero in [
            |c: &mut OAuthConfig| c.code_ttl_seconds = 0,
            |c: &mut OAuthConfig| c.access_ttl_seconds = 0,
            |c: &mut OAuthConfig| c.refresh_ttl_seconds = 0,
            |c: &mut OAuthConfig| c.confirmation_ttl_seconds = 0,
            |c: &mut OAuthConfig| c.family_ttl_seconds = 0,
            |c: &mut OAuthConfig| c.refresh_reuse_grace_seconds = -1,
        ] {
            let mut c = base.clone();
            zero(&mut c);
            assert!(c.validate().is_err());
        }
        let mut c = base.clone();
        c.issuer = "  ".to_owned();
        assert!(c.validate().is_err());
        let mut c = base.clone();
        c.supported_scopes = Vec::new();
        assert!(c.validate().is_err());
    }

    #[test]
    fn confirmation_code_format_is_ten_unambiguous_chars() {
        let code = confirmation_code();
        assert_eq!(code.len(), 10);
        assert!(code.chars().all(|c| "ABCDEFGHJKLMNPQRSTUVWXYZ23456789".contains(c)), "{code}");
        // Sampling breadth: a modulo/division slip shrinking the alphabet
        // (e.g. only the first 8 symbols) is caught deterministically.
        let mut seen = std::collections::HashSet::new();
        for _ in 0..200 {
            seen.extend(confirmation_code().chars());
        }
        assert!(seen.len() > 16, "code alphabet collapsed: {seen:?}");
    }

    #[test]
    fn verify_pkce_rejects_bad_length_and_charset_directly() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let challenge = pkce(verifier);
        assert!(verify_pkce(verifier, &challenge));
        assert!(!verify_pkce("short", &challenge));
        let mut bad_charset = verifier.to_owned();
        bad_charset.replace_range(0..1, "!");
        assert!(!verify_pkce(&bad_charset, &pkce(&bad_charset)));
        let too_long = "a".repeat(129);
        assert!(!verify_pkce(&too_long, &pkce(&too_long)));
    }

    #[tokio::test]
    async fn authorize_rejects_plain_pkce_and_malformed_challenge() {
        let srv = server();
        let client = registered(&srv).await;
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let mut req = authorize_req(&client.client_id, verifier, None);
        req.code_challenge_method = "plain".to_owned();
        let err = srv.authorize(req, &identity(), 1_700_000_000).await.unwrap_err();
        assert!(matches!(err, OAuthError::InvalidRequest(_)), "{err:?}");
        let mut req = authorize_req(&client.client_id, verifier, None);
        req.code_challenge = "short".to_owned();
        let err = srv.authorize(req, &identity(), 1_700_000_000).await.unwrap_err();
        assert!(matches!(err, OAuthError::InvalidRequest(_)), "{err:?}");
        let mut req = authorize_req(&client.client_id, verifier, None);
        req.code_challenge = "!".repeat(43);
        let err = srv.authorize(req, &identity(), 1_700_000_000).await.unwrap_err();
        assert!(matches!(err, OAuthError::InvalidRequest(_)), "{err:?}");
    }

    #[tokio::test]
    async fn registration_rejects_overlong_credentialed_and_hostless_redirects() {
        let srv = server();
        let long = format!("https://app.example.com/{}", "a".repeat(2100));
        // Note: WHATWG parsing assigns a host even to "https:cb" /
        // "https:///cb" (special schemes tolerate missing slashes), so a
        // truly hostless https redirect is unreachable; the host check in
        // validate_redirect_uri is defense-in-depth for odd parse shapes.
        for uri in [long.as_str(), "https://user:pass@app.example.com/cb"] {
            let err = srv
                .register_client(
                    RegisterClientRequest {
                        redirect_uris: vec![uri.to_owned()],
                        grant_types: vec!["authorization_code".to_owned()],
                        scopes: "read".to_owned(),
                        confidential: true,
                    },
                    1_700_000_000,
                )
                .await
                .unwrap_err();
            assert!(matches!(err, OAuthError::InvalidRequest(_)), "{uri}: {err:?}");
        }
    }

    #[tokio::test]
    async fn discovery_and_protected_resource_metadata() {
        let srv = server();
        let meta = srv.discovery_metadata();
        assert_eq!(meta["issuer"], "https://auth.example.com");
        assert_eq!(meta["code_challenge_methods_supported"][0], "S256");
        let prm = srv.protected_resource_metadata("mcp");
        assert_eq!(prm["resource"], "mcp");
        assert_eq!(prm["authorization_servers"][0], "https://auth.example.com");
    }

    /// Delegating storage whose `replace_if_version` fails for
    /// access-token record writes while the flag is set (audit B8-D06
    /// failing-backend test): the encoded `TokenRecord` value carries
    /// `"kind":"Access"`, which distinguishes superseded-access kills
    /// from the refresh-token rotation CAS (`"kind":"Refresh"`).
    struct FailTokReplaceStorage {
        inner: Arc<InMemKvStorage>,
        fail_tok_replace: Arc<std::sync::atomic::AtomicBool>,
    }

    type BoxFut<T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'static>>;

    impl KvStorage for FailTokReplaceStorage {
        type Error = StorageError;

        fn capabilities(&self) -> Capabilities {
            KvStorage::capabilities(&*self.inner)
        }
        fn get(&self, key: &ScopedKey) -> BoxFut<Result<Option<Vec<u8>>, StorageError>> {
            self.inner.get(key)
        }
        fn put(&self, key: ScopedKey, value: Vec<u8>) -> BoxFut<Result<(), StorageError>> {
            self.inner.put(key, value)
        }
        fn remove(&self, key: &ScopedKey) -> BoxFut<Result<(), StorageError>> {
            self.inner.remove(key)
        }
    }

    impl VersionedStorage for FailTokReplaceStorage {
        type Error = StorageError;

        fn capabilities(&self) -> Capabilities {
            VersionedStorage::capabilities(&*self.inner)
        }
        fn observe(&self, key: &ScopedKey) -> BoxFut<Result<Observed, StorageError>> {
            self.inner.observe(key)
        }
        fn insert_if_absent(
            &self,
            key: ScopedKey,
            value: Vec<u8>,
        ) -> BoxFut<Result<InsertOutcome, StorageError>> {
            self.inner.insert_if_absent(key, value)
        }
        fn replace_if_version(
            &self,
            key: &ScopedKey,
            expected: Version,
            value: Vec<u8>,
        ) -> BoxFut<Result<ConditionalOutcome, StorageError>> {
            let fail = self.fail_tok_replace.load(std::sync::atomic::Ordering::Relaxed)
                && key.key().starts_with("tok:")
                && value.windows(15).any(|w| w == br#""kind":"Access""#);
            if fail {
                Box::pin(async move {
                    Err(StorageError::Backend(Box::new(std::io::Error::other(
                        "injected tok replace failure",
                    ))))
                })
            } else {
                self.inner.replace_if_version(key, expected, value)
            }
        }
        fn remove_if_version(
            &self,
            key: &ScopedKey,
            expected: Version,
        ) -> BoxFut<Result<ConditionalOutcome, StorageError>> {
            self.inner.remove_if_version(key, expected)
        }
    }

    #[tokio::test]
    async fn rotation_aborts_when_superseded_access_kill_fails() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let fail = Arc::new(AtomicBool::new(false));
        let storage = Arc::new(FailTokReplaceStorage {
            inner: InMemKvStorage::new(),
            fail_tok_replace: Arc::clone(&fail),
        });
        let srv = OAuthServer::new(
            storage,
            Scope::new("oauth-test").unwrap(),
            OAuthConfig {
                issuer: "https://auth.example.com".to_owned(),
                supported_scopes: vec!["read".to_owned(), "write".to_owned()],
                ..Default::default()
            },
        );
        let client = srv
            .register_client(
                RegisterClientRequest {
                    redirect_uris: vec!["https://app.example.com/cb".to_owned()],
                    grant_types: vec!["authorization_code".to_owned(), "refresh_token".to_owned()],
                    scopes: "read write".to_owned(),
                    confidential: true,
                },
                1_700_000_000,
            )
            .await
            .unwrap();
        let secret = client.client_secret.clone().unwrap();
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let code = srv
            .authorize(
                AuthorizeRequest {
                    client_id: client.client_id.clone(),
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    scope: "read".to_owned(),
                    state: Some("xyz".to_owned()),
                    code_challenge: pkce(verifier),
                    code_challenge_method: "S256".to_owned(),
                    resource: Some("mcp".to_owned()),
                },
                &identity(),
                1_700_000_000,
            )
            .await
            .unwrap();
        let pair = srv
            .exchange_code(
                CodeExchangeRequest {
                    code,
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    code_verifier: verifier.to_owned(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret.clone()),
                },
                1_700_000_100,
            )
            .await
            .unwrap();
        let refresh_req = || RefreshRequest {
            refresh_token: pair.refresh_token.clone().unwrap(),
            client_id: client.client_id.clone(),
            client_secret: Some(secret.clone()),
        };

        // Audit B8-D06 reproducer: kills of superseded access tokens
        // fail in the backend. Before the fix the error was swallowed
        // (`let _ =`), rotation proceeded, and the superseded access
        // token stayed valid — contradicting the documented
        // "rotation also revokes the superseded access token".
        fail.store(true, Ordering::Relaxed);
        let res = srv.refresh(refresh_req(), 1_700_000_300).await;
        assert!(matches!(res, Err(OAuthError::Storage(_))), "{res:?}");

        // The rotation was aborted before its CAS, so the same refresh
        // token remains usable; the retry kills the superseded access
        // token as documented.
        fail.store(false, Ordering::Relaxed);
        let pair2 = srv
            .refresh(refresh_req(), 1_700_000_300)
            .await
            .expect("refresh still usable after aborted rotation");
        assert!(matches!(
            srv.validate_access(&pair.access_token, Some("read"), Some("mcp"), 1_700_000_310).await,
            Err(OAuthError::InvalidGrant)
        ));
        assert!(srv
            .validate_access(&pair2.access_token, Some("read"), Some("mcp"), 1_700_000_310)
            .await
            .is_ok());
    }

    /// Delegating storage that can fail each persistence boundary of
    /// the post-rotation mint sequence (family append, access-token
    /// insert, refresh-token insert) while armed (hunt fault
    /// injection): rotation CAS commits first, so a mint failure
    /// lands in the already-rotated state.
    struct FailMintStorage {
        inner: Arc<InMemKvStorage>,
        fail_fam_replace: Arc<std::sync::atomic::AtomicBool>,
        fail_tok_insert: Arc<std::sync::atomic::AtomicBool>,
        fail_refresh_insert: Arc<std::sync::atomic::AtomicBool>,
    }

    impl FailMintStorage {
        fn injected() -> StorageError {
            StorageError::Backend(Box::new(std::io::Error::other("injected mint failure")))
        }
    }

    impl KvStorage for FailMintStorage {
        type Error = StorageError;

        fn capabilities(&self) -> Capabilities {
            KvStorage::capabilities(&*self.inner)
        }
        fn get(&self, key: &ScopedKey) -> BoxFut<Result<Option<Vec<u8>>, StorageError>> {
            self.inner.get(key)
        }
        fn put(&self, key: ScopedKey, value: Vec<u8>) -> BoxFut<Result<(), StorageError>> {
            self.inner.put(key, value)
        }
        fn remove(&self, key: &ScopedKey) -> BoxFut<Result<(), StorageError>> {
            self.inner.remove(key)
        }
    }

    impl VersionedStorage for FailMintStorage {
        type Error = StorageError;

        fn capabilities(&self) -> Capabilities {
            VersionedStorage::capabilities(&*self.inner)
        }
        fn observe(&self, key: &ScopedKey) -> BoxFut<Result<Observed, StorageError>> {
            self.inner.observe(key)
        }
        fn insert_if_absent(
            &self,
            key: ScopedKey,
            value: Vec<u8>,
        ) -> BoxFut<Result<InsertOutcome, StorageError>> {
            use std::sync::atomic::Ordering::Relaxed;
            let fail = key.key().starts_with("tok:")
                && (self.fail_tok_insert.load(Relaxed)
                    || (self.fail_refresh_insert.load(Relaxed)
                        && value.windows(16).any(|w| w == br#""kind":"Refresh""#)));
            if fail {
                Box::pin(async move { Err(FailMintStorage::injected()) })
            } else {
                self.inner.insert_if_absent(key, value)
            }
        }
        fn replace_if_version(
            &self,
            key: &ScopedKey,
            expected: Version,
            value: Vec<u8>,
        ) -> BoxFut<Result<ConditionalOutcome, StorageError>> {
            use std::sync::atomic::Ordering::Relaxed;
            if self.fail_fam_replace.load(Relaxed) && key.key().starts_with("fam:") {
                Box::pin(async move { Err(FailMintStorage::injected()) })
            } else {
                self.inner.replace_if_version(key, expected, value)
            }
        }
        fn remove_if_version(
            &self,
            key: &ScopedKey,
            expected: Version,
        ) -> BoxFut<Result<ConditionalOutcome, StorageError>> {
            self.inner.remove_if_version(key, expected)
        }
    }

    struct MintFaultRig {
        srv: OAuthServer<FailMintStorage>,
        fail_fam_replace: Arc<std::sync::atomic::AtomicBool>,
        fail_tok_insert: Arc<std::sync::atomic::AtomicBool>,
        fail_refresh_insert: Arc<std::sync::atomic::AtomicBool>,
        client_id: String,
        secret: String,
        refresh_plain: String,
    }

    async fn mint_fault_rig() -> MintFaultRig {
        use std::sync::atomic::AtomicBool;
        let flags = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        let storage = Arc::new(FailMintStorage {
            inner: InMemKvStorage::new(),
            fail_fam_replace: Arc::clone(&flags.0),
            fail_tok_insert: Arc::clone(&flags.1),
            fail_refresh_insert: Arc::clone(&flags.2),
        });
        let srv = OAuthServer::new(
            storage,
            Scope::new("oauth-test").unwrap(),
            OAuthConfig {
                issuer: "https://auth.example.com".to_owned(),
                supported_scopes: vec!["read".to_owned(), "write".to_owned()],
                ..Default::default()
            },
        );
        let client = srv
            .register_client(
                RegisterClientRequest {
                    redirect_uris: vec!["https://app.example.com/cb".to_owned()],
                    grant_types: vec!["authorization_code".to_owned(), "refresh_token".to_owned()],
                    scopes: "read write".to_owned(),
                    confidential: true,
                },
                1_700_000_000,
            )
            .await
            .unwrap();
        let secret = client.client_secret.clone().unwrap();
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let code = srv
            .authorize(
                AuthorizeRequest {
                    client_id: client.client_id.clone(),
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    scope: "read".to_owned(),
                    state: Some("xyz".to_owned()),
                    code_challenge: pkce(verifier),
                    code_challenge_method: "S256".to_owned(),
                    resource: Some("mcp".to_owned()),
                },
                &identity(),
                1_700_000_000,
            )
            .await
            .unwrap();
        let pair = srv
            .exchange_code(
                CodeExchangeRequest {
                    code,
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    code_verifier: verifier.to_owned(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret.clone()),
                },
                1_700_000_100,
            )
            .await
            .unwrap();
        MintFaultRig {
            srv,
            fail_fam_replace: flags.0,
            fail_tok_insert: flags.1,
            fail_refresh_insert: flags.2,
            client_id: client.client_id,
            secret,
            refresh_plain: pair.refresh_token.unwrap(),
        }
    }

    impl MintFaultRig {
        fn refresh_req(&self) -> RefreshRequest {
            RefreshRequest {
                refresh_token: self.refresh_plain.clone(),
                client_id: self.client_id.clone(),
                client_secret: Some(self.secret.clone()),
            }
        }

        async fn tok_record(&self, plain: &str) -> Option<TokenRecord> {
            let key = self.srv.key(format!("tok:{}", sha256_hex(plain.as_bytes()))).unwrap();
            self.srv.get_record(&key).await.unwrap()
        }

        async fn record_by_hash(&self, hash: &str) -> Option<TokenRecord> {
            let key = self.srv.key(format!("tok:{hash}")).unwrap();
            self.srv.get_record(&key).await.unwrap()
        }

        async fn family(&self, family_id: &str) -> FamilyRecord {
            let key = self.srv.key(format!("fam:{family_id}")).unwrap();
            self.srv.get_record(&key).await.unwrap().expect("family record exists")
        }

        /// Common postconditions of a mint failure after the rotation
        /// CAS committed, plus the documented fail-closed retry
        /// semantics (plain InvalidGrant inside the grace window —
        /// the family is NOT punished; RefreshTokenReuse + family
        /// revocation only after the grace window expires).
        async fn assert_failed_mint_state(&self, now: i64) {
            use std::sync::atomic::Ordering;
            self.fail_fam_replace.store(false, Ordering::Relaxed);
            self.fail_tok_insert.store(false, Ordering::Relaxed);
            self.fail_refresh_insert.store(false, Ordering::Relaxed);

            let rotated = self.tok_record(&self.refresh_plain).await.expect("old record");
            assert!(rotated.revoked, "rotation CAS committed");
            let successor_hash = rotated.replaced_by.clone().expect("replaced_by named");
            assert_eq!(rotated.rotated_at_unix, Some(now));
            assert!(
                self.record_by_hash(&successor_hash).await.is_none(),
                "successor refresh record was never stored"
            );
            let family_id = rotated.family_id.clone();
            assert!(!self.family(&family_id).await.revoked);

            let within = self.srv.refresh(self.refresh_req(), now).await;
            assert!(
                matches!(within, Err(OAuthError::InvalidGrant)),
                "within-grace retry: {within:?}"
            );
            assert!(
                !self.family(&family_id).await.revoked,
                "within-grace retry must not revoke the family"
            );

            // Boundary: exactly at the grace limit (+30s with the
            // default config) is still inside the window (`<=`).
            let boundary = self.srv.refresh(self.refresh_req(), now + 30).await;
            assert!(
                matches!(boundary, Err(OAuthError::InvalidGrant)),
                "at-grace-boundary retry: {boundary:?}"
            );
            assert!(!self.family(&family_id).await.revoked);

            let after = self.srv.refresh(self.refresh_req(), now + 31).await;
            assert!(
                matches!(after, Err(OAuthError::RefreshTokenReuse)),
                "after-grace replay: {after:?}"
            );
            assert!(
                self.family(&family_id).await.revoked,
                "after-grace replay revokes the family (fail-closed)"
            );
        }
    }

    #[tokio::test]
    async fn refresh_mint_fault_at_family_append_fails_closed() {
        use std::sync::atomic::Ordering;
        let rig = mint_fault_rig().await;
        let before = rig.tok_record(&rig.refresh_plain).await.unwrap();
        let hashes_before = rig.family(&before.family_id).await.token_hashes.len();
        rig.fail_fam_replace.store(true, Ordering::Relaxed);
        let now = 1_700_000_300;
        let res = rig.srv.refresh(rig.refresh_req(), now).await;
        assert!(matches!(res, Err(OAuthError::Storage(_))), "fam append fault: {res:?}");
        assert_eq!(
            rig.family(&before.family_id).await.token_hashes.len(),
            hashes_before,
            "family append never landed"
        );
        rig.assert_failed_mint_state(now).await;
    }

    #[tokio::test]
    async fn refresh_mint_fault_at_token_inserts_fails_closed() {
        use std::sync::atomic::Ordering;
        let rig = mint_fault_rig().await;
        let before = rig.tok_record(&rig.refresh_plain).await.unwrap();
        let hashes_before = rig.family(&before.family_id).await.token_hashes.len();
        rig.fail_tok_insert.store(true, Ordering::Relaxed);
        let now = 1_700_000_300;
        let res = rig.srv.refresh(rig.refresh_req(), now).await;
        assert!(matches!(res, Err(OAuthError::Storage(_))), "tok insert fault: {res:?}");
        // Family append landed first: both successor hashes are
        // recorded (phantom entries with no token records).
        let family = rig.family(&before.family_id).await;
        assert_eq!(family.token_hashes.len(), hashes_before + 2);
        for hash in &family.token_hashes[hashes_before..] {
            assert!(rig.record_by_hash(hash).await.is_none(), "phantom hash {hash}");
        }
        // The phantom refresh hash is exactly the successor the
        // rotation CAS named in replaced_by.
        let rotated = rig.tok_record(&rig.refresh_plain).await.unwrap();
        assert_eq!(
            rotated.replaced_by.as_deref(),
            Some(family.token_hashes[hashes_before + 1].as_str())
        );
        rig.assert_failed_mint_state(now).await;
    }

    #[tokio::test]
    async fn refresh_mint_fault_at_refresh_insert_leaves_orphan_access() {
        use std::sync::atomic::Ordering;
        let rig = mint_fault_rig().await;
        let before = rig.tok_record(&rig.refresh_plain).await.unwrap();
        let hashes_before = rig.family(&before.family_id).await.token_hashes.len();
        rig.fail_refresh_insert.store(true, Ordering::Relaxed);
        let now = 1_700_000_300;
        let res = rig.srv.refresh(rig.refresh_req(), now).await;
        assert!(matches!(res, Err(OAuthError::Storage(_))), "refresh insert fault: {res:?}");
        // Access insert landed (orphan record, plaintext lost with
        // the failed mint); refresh insert never landed.
        let family = rig.family(&before.family_id).await;
        assert_eq!(family.token_hashes.len(), hashes_before + 2);
        let access_hash = family.token_hashes[hashes_before].clone();
        let refresh_hash = family.token_hashes[hashes_before + 1].clone();
        let orphan = rig.record_by_hash(&access_hash).await.expect("orphan access record");
        assert_eq!(orphan.kind, TokenKind::Access);
        assert!(!orphan.revoked);
        assert!(rig.record_by_hash(&refresh_hash).await.is_none());
        let rotated = rig.tok_record(&rig.refresh_plain).await.unwrap();
        assert_eq!(rotated.replaced_by.as_deref(), Some(refresh_hash.as_str()));
        rig.assert_failed_mint_state(now).await;
    }
}
