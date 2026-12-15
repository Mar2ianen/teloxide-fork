//! Identity, principal, and authorization contracts.
//!
//! The crate verifies proofs and carries principals; *policy* (which
//! scopes exist, who may do what) always belongs to the consuming
//! application. Authorization helpers here are strictly fail-closed.

use serde::{Deserialize, Serialize};

/// Provider-scoped subject identity: `(provider_id, subject)`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PrincipalId {
    pub provider: String,
    pub subject: String,
}

impl PrincipalId {
    pub fn new(provider: impl Into<String>, subject: impl Into<String>) -> Self {
        Self { provider: provider.into(), subject: subject.into() }
    }
}

/// Output of a successful identity-provider verification.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthenticatedIdentity {
    pub provider: String,
    pub subject: String,
    pub display_name: Option<String>,
    pub username: Option<String>,
    /// Unix seconds when the proof was issued (`auth_date`).
    pub auth_time_unix: i64,
}

impl AuthenticatedIdentity {
    pub fn principal_id(&self) -> PrincipalId {
        PrincipalId::new(self.provider.clone(), self.subject.clone())
    }

    pub fn into_principal(self) -> Principal {
        Principal {
            id: self.principal_id(),
            display_name: self.display_name,
            username: self.username,
        }
    }
}

/// An authenticated principal as seen by application handlers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Principal {
    pub id: PrincipalId,
    pub display_name: Option<String>,
    pub username: Option<String>,
}

/// An identity provider: verifies provider-specific proof and returns an
/// [`AuthenticatedIdentity`]. Implementations must fail closed.
///
/// The trait is intentionally generic over the proof type: each provider
/// defines what it accepts (a parsed widget payload, a raw `initData`
/// string, ...). Identities must only ever be minted by a successful
/// `verify` — hand-constructing [`AuthenticatedIdentity`] values bypasses
/// proof and is a consumer-side trust decision.
pub trait IdentityProvider<Proof: ?Sized> {
    /// Stable provider identifier recorded in [`PrincipalId::provider`]
    /// (e.g. `"telegram-widget"`, `"telegram-miniapp"`, `"telegram-oidc"`).
    fn provider_id(&self) -> &str;

    fn verify(
        &self,
        proof: &Proof,
        now_unix: i64,
    ) -> Result<AuthenticatedIdentity, crate::error::AuthError>;
}

/// Normalizes a scope string: whitespace-split, deduplicated, sorted,
/// space-joined. Empty input normalizes to empty (grants nothing).
pub fn normalize_scopes(scopes: &str) -> String {
    let mut parts: Vec<&str> = scopes.split_whitespace().collect();
    parts.sort_unstable();
    parts.dedup();
    parts.join(" ")
}

/// Fail-closed scope check: `required` (a single scope token) must be
/// present in `granted`. An empty `granted` allows nothing; an empty
/// `required` means "no specific scope needed" and allows any principal.
pub fn scope_allows(granted: &str, required: &str) -> bool {
    if required.is_empty() {
        return true;
    }
    granted.split_whitespace().any(|scope| scope == required)
}

/// Consumer-implemented authorization decision over a [`Principal`].
/// Implementations must deny by default (unknown scopes, missing grants).
pub trait Authorizer {
    /// Whether `principal` may perform `action` in `resource` context.
    /// `required_scope` is the single scope token the resource requires
    /// (empty = authentication-only endpoint).
    fn authorize(&self, principal: &Principal, resource: &str, required_scope: &str) -> bool;
}

/// Random identifier/code material from OS-seeded randomness, base64url
/// without padding. Used for client ids, codes, and tokens.
///
/// Bare `wasm32-unknown-unknown` has no OS randomness: enable the
/// crate's opt-in `wasm-js` feature (Web Crypto via `getrandom`'s
/// `wasm_js` backend) there, otherwise the first mint panics at runtime
/// when `rand` finds no entropy source. Native/Emscripten targets use
/// `rand`'s platform backends and need no feature.
pub fn random_token(num_bytes: usize) -> String {
    use base64::Engine as _;
    let bytes: Vec<u8> = (0..num_bytes).map(|_| rand::random::<u8>()).collect();
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// Lowercase hex of SHA-256 over `bytes` (token/code lookup keys at rest).
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_allows_is_fail_closed() {
        assert!(scope_allows("a b", "a"));
        assert!(scope_allows("a b", ""));
        assert!(!scope_allows("", "a"), "empty grants must allow nothing");
        assert!(!scope_allows("a", "b"));
        assert!(!scope_allows("ab", "a"), "scope matching is token-exact, not substring");
    }

    #[test]
    fn normalize_scopes_dedups_and_sorts() {
        assert_eq!(normalize_scopes("b a b  a"), "a b");
        assert_eq!(normalize_scopes(""), "");
        assert_eq!(normalize_scopes("  read   write "), "read write");
    }
}
