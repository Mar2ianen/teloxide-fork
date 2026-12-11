//! Authentication and OAuth primitives for teloxide applications.
//!
//! Layered design (see `docs/teloxide-auth.md` in teloxide-fork):
//! identity providers verify proofs (Telegram widget / Mini App
//! `initData` / bot confirmation), [`Principal`] carries the authenticated
//! subject, and authorization policy stays with the consumer. The opt-in
//! `storage` feature provides an OAuth2 authorization-server core
//! (registration, code+PKCE, rotation/revocation, resource-bound tokens)
//! over `teloxide-storage` V2 contracts. The core is transport- and
//! database-independent.

pub mod error;
pub mod identity;
pub mod telegram;

#[cfg(feature = "storage")]
pub mod oauth;

pub use error::{AuthError, OAuthError};
pub use identity::{
    normalize_scopes, random_token, scope_allows, sha256_hex, AuthenticatedIdentity, Authorizer,
    IdentityProvider, Principal, PrincipalId,
};
pub use telegram::{verify_init_data, verify_login_widget, LoginWidget, MiniAppUser};

#[cfg(feature = "storage")]
pub use oauth::{
    AuthorizeRequest, BotAuthorizationStarted, BotAuthorizationStatus, ClientRecord,
    CodeExchangeRequest, OAuthConfig, OAuthServer, RefreshRequest, RegisterClientRequest,
    RegisteredClient, RevokeRequest, TokenPair, ValidatedAccess,
};
