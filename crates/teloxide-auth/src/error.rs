//! Typed errors for identity verification and the OAuth server core.
//!
//! Error messages never embed user-supplied payloads, signatures, tokens,
//! or stored records.

use std::fmt;

/// Identity verification failures (fail-closed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthError {
    /// Signature/hash mismatch (including malformed hash encoding).
    InvalidSignature,
    /// `auth_date` is stale or implausibly in the future.
    Expired,
    /// Required field missing or unparsable.
    MalformedInput(&'static str),
    /// Verified proof belongs to a different bot/audience than configured.
    WrongAudience,
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSignature => f.write_str("invalid signature"),
            Self::Expired => f.write_str("authentication proof expired"),
            Self::MalformedInput(what) => write!(f, "malformed input: {what}"),
            Self::WrongAudience => f.write_str("authentication proof is for a different bot"),
        }
    }
}

impl std::error::Error for AuthError {}

/// OAuth2 protocol errors. `code()` returns the standard RFC 6749 error
/// identifier for the wire.
#[derive(Debug)]
pub enum OAuthError {
    InvalidRequest(&'static str),
    InvalidClient,
    InvalidGrant,
    UnauthorizedClient,
    UnsupportedGrantType,
    InvalidScope,
    /// Refresh-token reuse detected; the whole token family was revoked.
    RefreshTokenReuse,
    #[cfg(feature = "storage")]
    Storage(teloxide_storage::v2::StorageError),
    MalformedStoredRecord,
}

impl OAuthError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidRequest(_) => "invalid_request",
            Self::InvalidClient => "invalid_client",
            Self::InvalidGrant | Self::RefreshTokenReuse => "invalid_grant",
            Self::UnauthorizedClient => "unauthorized_client",
            Self::UnsupportedGrantType => "unsupported_grant_type",
            Self::InvalidScope => "invalid_scope",
            Self::MalformedStoredRecord => "server_error",
            #[cfg(feature = "storage")]
            Self::Storage(_) => "server_error",
        }
    }
}

impl fmt::Display for OAuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRequest(what) => write!(f, "invalid_request: {what}"),
            Self::InvalidClient => f.write_str("invalid_client"),
            Self::InvalidGrant => f.write_str("invalid_grant"),
            Self::UnauthorizedClient => f.write_str("unauthorized_client"),
            Self::UnsupportedGrantType => f.write_str("unsupported_grant_type"),
            Self::InvalidScope => f.write_str("invalid_scope"),
            Self::RefreshTokenReuse => f.write_str("refresh token reuse detected; family revoked"),
            #[cfg(feature = "storage")]
            Self::Storage(err) => write!(f, "storage error: {err}"),
            Self::MalformedStoredRecord => f.write_str("stored record is malformed"),
        }
    }
}

impl std::error::Error for OAuthError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            #[cfg(feature = "storage")]
            Self::Storage(err) => Some(err),
            _ => None,
        }
    }
}

#[cfg(feature = "storage")]
impl From<teloxide_storage::v2::StorageError> for OAuthError {
    fn from(err: teloxide_storage::v2::StorageError) -> Self {
        Self::Storage(err)
    }
}
