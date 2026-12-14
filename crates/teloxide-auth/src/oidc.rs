//! Telegram OIDC identity provider: RS256 `id_token` verification.
//!
//! Telegram's OIDC discovery document lives at
//! `https://oauth.telegram.org/.well-known/openid-configuration`; its
//! `jwks_uri` publishes the RSA signing keys. This module is
//! transport-independent by design: the consumer fetches discovery/JWKS
//! over HTTPS, caches them, and constructs a [`TelegramOidcVerifier`]
//! from the JWKS document. Key rotation is the consumer's loop: rebuild
//! the verifier when a token arrives with an unknown `kid`.
//!
//! Verification is fail-closed and pinned: only `RS256` is accepted (no
//! algorithm negotiation, no `none`, no HMAC confusion), the issuer must
//! match exactly, the audience must contain the configured client id,
//! `exp`/`nbf`/`iat` are checked against the caller's clock with a small
//! explicit leeway, and a caller-supplied expected `nonce` must match
//! when present.

use std::collections::BTreeMap;

use base64::Engine as _;
use rsa::{pkcs1v15::Pkcs1v15Sign, BoxedUint, PublicKey};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::{
    error::AuthError,
    identity::{AuthenticatedIdentity, IdentityProvider},
};

const DEFAULT_LEEWAY_SECONDS: i64 = 60;

fn b64url_decode(segment: &str) -> Result<Vec<u8>, AuthError> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(segment)
        .map_err(|_| AuthError::MalformedInput("base64url segment"))
}

#[derive(Deserialize)]
struct Jwk {
    kid: String,
    kty: String,
    n: String,
    e: String,
    #[serde(rename = "use", default)]
    key_use: Option<String>,
    #[serde(default)]
    alg: Option<String>,
}

#[derive(Deserialize)]
struct Jwks {
    keys: Vec<Jwk>,
}

#[derive(Deserialize)]
struct IdTokenHeader {
    alg: String,
    kid: String,
    #[serde(default)]
    typ: Option<String>,
}

#[derive(Deserialize)]
struct IdTokenClaims {
    iss: String,
    aud: serde_json::Value,
    sub: String,
    exp: i64,
    /// Required: `auth_time_unix` must be a proof-issuance time, never a
    /// verifier-clock fallback. Telegram always sends `iat`.
    iat: i64,
    #[serde(default)]
    nbf: Option<i64>,
    #[serde(default)]
    nonce: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    given_name: Option<String>,
    #[serde(default)]
    family_name: Option<String>,
    #[serde(default)]
    preferred_username: Option<String>,
}

/// Verifies Telegram OIDC `id_token`s against a consumer-supplied JWKS.
///
/// Replay binding: flows that issued a `nonce` claim must call
/// [`verify_id_token`](Self::verify_id_token) with
/// `Some(expected_nonce)` — the [`IdentityProvider`] trait path carries
/// no nonce expectation and passes `None`, so nonce-issuing flows using
/// the trait lose replay binding silently (audit B8-D03, triaged
/// not-auto-bug: the nonce is optional by flow, but the trait shortcut
/// must not be mistaken for nonce checking).
#[derive(Clone)]
pub struct TelegramOidcVerifier {
    issuer: String,
    client_id: String,
    keys: BTreeMap<String, PublicKey>,
    leeway_seconds: i64,
}

impl std::fmt::Debug for TelegramOidcVerifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TelegramOidcVerifier")
            .field("issuer", &self.issuer)
            .field("client_id", &self.client_id)
            .field("key_count", &self.keys.len())
            .field("leeway_seconds", &self.leeway_seconds)
            .finish()
    }
}

impl TelegramOidcVerifier {
    /// Builds a verifier from a JWKS JSON document (the `jwks_uri`
    /// payload). Only RSA keys are accepted; duplicate `kid`s, empty key
    /// sets and malformed documents are rejected.
    pub fn new(
        issuer: impl Into<String>,
        client_id: impl Into<String>,
        jwks_json: &str,
    ) -> Result<Self, AuthError> {
        Self::with_leeway(issuer, client_id, jwks_json, DEFAULT_LEEWAY_SECONDS)
    }

    pub fn with_leeway(
        issuer: impl Into<String>,
        client_id: impl Into<String>,
        jwks_json: &str,
        leeway_seconds: i64,
    ) -> Result<Self, AuthError> {
        let issuer = issuer.into();
        let client_id = client_id.into();
        if issuer.is_empty() || client_id.is_empty() {
            return Err(AuthError::MalformedInput("issuer/client_id must be non-empty"));
        }
        if !(0..=3600).contains(&leeway_seconds) {
            return Err(AuthError::MalformedInput("leeway_seconds"));
        }
        // Bound the whole document before parsing (audit B8-D01):
        // 32 keys max, each with a capped modulus encoding below.
        if jwks_json.len() > 256 * 1024 {
            return Err(AuthError::MalformedInput("jwks too large"));
        }
        let jwks: Jwks =
            serde_json::from_str(jwks_json).map_err(|_| AuthError::MalformedInput("jwks"))?;
        if jwks.keys.is_empty() || jwks.keys.len() > 32 {
            return Err(AuthError::MalformedInput("jwks must contain 1..=32 keys"));
        }
        let mut keys = BTreeMap::new();
        for jwk in jwks.keys {
            if jwk.kty != "RSA" {
                return Err(AuthError::MalformedInput("jwks key type must be RSA"));
            }
            if jwk.kid.is_empty() {
                return Err(AuthError::MalformedInput("jwks kid must be non-empty"));
            }
            if jwk.key_use.as_deref() == Some("enc")
                || jwk.alg.as_deref().is_some_and(|alg| alg != "RS256")
            {
                return Err(AuthError::MalformedInput("jwks key is not an RS256 signing key"));
            }
            // Bound before materialising (audit B8-D01): cap the encoded
            // lengths first (generous padding allowance: a 2048-bit
            // modulus is ~344 b64 chars; 8192 chars still bounds decoded
            // size to ~6 KiB), then trim useless leading zeros and cap
            // decoded sizes (n <= 8192-bit modulus, small exponent), so
            // limb counts track real key size, not padding.
            if jwk.n.len() > 8192 || jwk.e.len() > 256 {
                return Err(AuthError::MalformedInput("jwks RSA parameters out of bounds"));
            }
            fn trim_leading_zeros(bytes: &[u8]) -> &[u8] {
                let start =
                    bytes.iter().position(|b| *b != 0).unwrap_or(bytes.len().saturating_sub(1));
                &bytes[start..]
            }
            let n_bytes = b64url_decode(&jwk.n)?;
            let e_bytes = b64url_decode(&jwk.e)?;
            let n_trimmed = trim_leading_zeros(&n_bytes);
            let e_trimmed = trim_leading_zeros(&e_bytes);
            if n_trimmed.is_empty()
                || e_trimmed.is_empty()
                || n_trimmed.len() > 1024
                || e_trimmed.len() > 64
            {
                return Err(AuthError::MalformedInput("jwks RSA parameters out of bounds"));
            }
            // Minimum-strength sanity (audit B8-D02): at least a
            // 2048-bit modulus (effective bits of the trimmed form) and
            // an odd exponent >= 3 (e = 1 is the identity map; even
            // exponents are not valid RSA public exponents).
            let modulus_bits =
                (n_trimmed.len() - 1) * 8 + (8 - n_trimmed[0].leading_zeros() as usize);
            let exponent_too_small = e_trimmed.len() == 1 && e_trimmed[0] < 3;
            if modulus_bits < 2048
                || exponent_too_small
                || e_trimmed[e_trimmed.len() - 1].is_multiple_of(2)
            {
                return Err(AuthError::MalformedInput("jwks RSA parameters out of bounds"));
            }
            let precision = |bytes: &[u8]| (bytes.len() * 8).max(8) as u32;
            let n = BoxedUint::from_be_slice(n_trimmed, precision(n_trimmed))
                .map_err(|_| AuthError::MalformedInput("jwks RSA modulus"))?;
            let e = BoxedUint::from_be_slice(e_trimmed, precision(e_trimmed))
                .map_err(|_| AuthError::MalformedInput("jwks RSA exponent"))?;
            let public =
                PublicKey::new(n, e).map_err(|_| AuthError::MalformedInput("jwks RSA key"))?;
            if keys.insert(jwk.kid, public).is_some() {
                return Err(AuthError::MalformedInput("jwks duplicate kid"));
            }
        }
        Ok(Self { issuer, client_id, keys, leeway_seconds })
    }

    /// Verifies an `id_token` and returns the authenticated identity.
    /// `expected_nonce`, when `Some`, must match the token's `nonce`
    /// claim exactly (a token without a nonce claim then fails).
    ///
    /// Note: `name`/`preferred_username` claims flow into the identity
    /// verbatim. They are Telegram-signed but attacker-controlled
    /// profile data (newlines, markup) — consumers must encode on
    /// output/log, as with any untrusted profile field.
    pub fn verify_id_token(
        &self,
        token: &str,
        expected_nonce: Option<&str>,
        now_unix: i64,
    ) -> Result<AuthenticatedIdentity, AuthError> {
        // Bound total size before any segment decoding (audit B8-D01);
        // real id_tokens are a few KiB (initData caps at 8 KiB).
        if token.len() > 16 * 1024 {
            return Err(AuthError::MalformedInput("id_token too large"));
        }
        let mut parts = token.split('.');
        let (header_b64, payload_b64, signature_b64) =
            match (parts.next(), parts.next(), parts.next(), parts.next()) {
                (Some(h), Some(p), Some(s), None) => (h, p, s),
                _ => return Err(AuthError::MalformedInput("id_token must have 3 segments")),
            };
        let header: IdTokenHeader = serde_json::from_slice(&b64url_decode(header_b64)?)
            .map_err(|_| AuthError::MalformedInput("id_token header"))?;
        if header.alg != "RS256" {
            return Err(AuthError::InvalidSignature);
        }
        if let Some(typ) = &header.typ {
            if !typ.eq_ignore_ascii_case("JWT") {
                return Err(AuthError::InvalidSignature);
            }
        }
        let public = self.keys.get(&header.kid).ok_or(AuthError::MalformedInput("unknown kid"))?;
        let signature = b64url_decode(signature_b64)?;
        let signing_input = format!("{header_b64}.{payload_b64}");
        let digest = Sha256::digest(signing_input.as_bytes());
        public
            .verify(Pkcs1v15Sign::new::<Sha256>(), &digest, &signature)
            .map_err(|_| AuthError::InvalidSignature)?;

        // Claims are only trusted after the signature above verifies.
        let claims: IdTokenClaims = serde_json::from_slice(&b64url_decode(payload_b64)?)
            .map_err(|_| AuthError::MalformedInput("id_token claims"))?;
        if claims.iss != self.issuer {
            return Err(AuthError::WrongAudience);
        }
        let audience_ok = match &claims.aud {
            serde_json::Value::String(single) => single == &self.client_id,
            serde_json::Value::Array(list) => {
                // Strict: every member must be a string.
                list.iter().all(|v| v.is_string())
                    && list.iter().any(|v| v.as_str() == Some(self.client_id.as_str()))
            }
            _ => false,
        };
        if !audience_ok {
            return Err(AuthError::WrongAudience);
        }
        if claims.sub.is_empty() {
            return Err(AuthError::MalformedInput("sub"));
        }
        if now_unix > claims.exp.saturating_add(self.leeway_seconds) {
            return Err(AuthError::Expired);
        }
        if let Some(nbf) = claims.nbf {
            if now_unix.saturating_add(self.leeway_seconds) < nbf {
                return Err(AuthError::Expired);
            }
        }
        if claims.iat > now_unix.saturating_add(self.leeway_seconds) {
            return Err(AuthError::Expired);
        }
        if let Some(expected) = expected_nonce {
            if claims.nonce.as_deref() != Some(expected) {
                return Err(AuthError::WrongAudience);
            }
        }
        let display_name =
            claims.name.clone().or_else(|| match (&claims.given_name, &claims.family_name) {
                (Some(given), Some(family)) => Some(format!("{given} {family}")),
                (given, None) => given.clone(),
                (None, family) => family.clone(),
            });
        Ok(AuthenticatedIdentity {
            provider: "telegram-oidc".to_owned(),
            subject: claims.sub,
            display_name,
            username: claims.preferred_username,
            auth_time_unix: claims.iat,
        })
    }
}

impl IdentityProvider<str> for TelegramOidcVerifier {
    fn provider_id(&self) -> &str {
        "telegram-oidc"
    }

    fn verify(&self, proof: &str, now_unix: i64) -> Result<AuthenticatedIdentity, AuthError> {
        // The trait carries no nonce expectation: flows that issued a
        // nonce must call verify_id_token directly.
        self.verify_id_token(proof, None, now_unix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsa::{traits::PublicKeyParts, PrivateKey};

    const ISSUER: &str = "https://oauth.telegram.org";
    const CLIENT_ID: &str = "1234567890-telegram-bot-client";
    const NOW: i64 = 1_700_000_000;

    fn test_key() -> (PrivateKey, String) {
        let mut rng = rand::rng();
        let private = PrivateKey::new(&mut rng, 2048).unwrap();
        let public = private.to_public_key();
        let jwks = serde_json::json!({
            "keys": [{
                "kid": "test-key-1",
                "kty": "RSA",
                "alg": "RS256",
                "use": "sig",
                "n": base64::engine::general_purpose::URL_SAFE_NO_PAD
                    .encode(public.n().to_be_bytes_trimmed_vartime().as_ref()),
                "e": base64::engine::general_purpose::URL_SAFE_NO_PAD
                    .encode(public.e().to_be_bytes_trimmed_vartime().as_ref()),
            }]
        })
        .to_string();
        (private, jwks)
    }

    fn b64(data: &[u8]) -> String {
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(data)
    }

    fn sign_token(
        private: &PrivateKey,
        header: serde_json::Value,
        claims: serde_json::Value,
    ) -> String {
        let signing_input = format!(
            "{}.{}",
            b64(serde_json::to_vec(&header).unwrap().as_slice()),
            b64(serde_json::to_vec(&claims).unwrap().as_slice())
        );
        let digest = Sha256::digest(signing_input.as_bytes());
        let signature = private.sign(Pkcs1v15Sign::new::<Sha256>(), &digest).unwrap();
        format!("{signing_input}.{}", b64(&signature))
    }

    fn header() -> serde_json::Value {
        serde_json::json!({ "alg": "RS256", "kid": "test-key-1", "typ": "JWT" })
    }

    fn claims() -> serde_json::Value {
        serde_json::json!({
            "iss": ISSUER,
            "aud": CLIENT_ID,
            "sub": "777000111",
            "exp": NOW + 3600,
            "iat": NOW - 10,
            "name": "Ada Lovelace",
            "preferred_username": "ada",
        })
    }

    fn verifier(jwks: &str) -> TelegramOidcVerifier {
        TelegramOidcVerifier::new(ISSUER, CLIENT_ID, jwks).unwrap()
    }

    #[test]
    fn valid_token_verifies_and_carries_identity() {
        let (private, jwks) = test_key();
        let token = sign_token(&private, header(), claims());
        let identity = verifier(&jwks).verify_id_token(&token, None, NOW).unwrap();
        assert_eq!(identity.provider, "telegram-oidc");
        assert_eq!(identity.subject, "777000111");
        assert_eq!(identity.display_name.as_deref(), Some("Ada Lovelace"));
        assert_eq!(identity.username.as_deref(), Some("ada"));
        assert_eq!(identity.auth_time_unix, NOW - 10);
    }

    #[test]
    fn array_audience_and_nonce_checked() {
        let (private, jwks) = test_key();
        let mut c = claims();
        c["aud"] = serde_json::json!(["someone-else", CLIENT_ID]);
        c["nonce"] = serde_json::json!("n-123");
        let token = sign_token(&private, header(), c);
        let v = verifier(&jwks);
        assert!(v.verify_id_token(&token, Some("n-123"), NOW).is_ok());
        assert!(matches!(
            v.verify_id_token(&token, Some("wrong"), NOW),
            Err(AuthError::WrongAudience)
        ));
        assert!(matches!(v.verify_id_token(&token, None, NOW), Ok(_) | Err(_)));
        // No expected nonce: nonce claim is simply not consulted.
        assert!(v.verify_id_token(&token, None, NOW).is_ok());
    }

    #[test]
    fn tampered_payload_and_wrong_signature_fail() {
        let (private, jwks) = test_key();
        let token = sign_token(&private, header(), claims());
        let parts: Vec<&str> = token.split('.').collect();
        let mut forged_claims = claims();
        forged_claims["sub"] = serde_json::json!("42");
        let forged = format!(
            "{}.{}.{}",
            parts[0],
            b64(serde_json::to_vec(&forged_claims).unwrap().as_slice()),
            parts[2]
        );
        assert!(matches!(
            verifier(&jwks).verify_id_token(&forged, None, NOW),
            Err(AuthError::InvalidSignature)
        ));
    }

    #[test]
    fn alg_confusion_and_unknown_kid_fail() {
        let (private, jwks) = test_key();
        for alg in ["none", "HS256", "RS384"] {
            let token = sign_token(
                &private,
                serde_json::json!({ "alg": alg, "kid": "test-key-1" }),
                claims(),
            );
            assert!(matches!(
                verifier(&jwks).verify_id_token(&token, None, NOW),
                Err(AuthError::InvalidSignature)
            ));
        }
        let token = sign_token(
            &private,
            serde_json::json!({ "alg": "RS256", "kid": "rotated-away" }),
            claims(),
        );
        assert!(verifier(&jwks).verify_id_token(&token, None, NOW).is_err());
    }

    #[test]
    fn issuer_audience_expiry_and_shape_fail_closed() {
        let (private, jwks) = test_key();
        let v = verifier(&jwks);
        let mut c = claims();
        c["iss"] = serde_json::json!("https://evil.example.com");
        let token = sign_token(&private, header(), c);
        assert!(matches!(v.verify_id_token(&token, None, NOW), Err(AuthError::WrongAudience)));

        let mut c = claims();
        c["aud"] = serde_json::json!("999999-other-client");
        let token = sign_token(&private, header(), c);
        assert!(matches!(v.verify_id_token(&token, None, NOW), Err(AuthError::WrongAudience)));

        let mut c = claims();
        c["exp"] = serde_json::json!(NOW - 3600);
        let token = sign_token(&private, header(), c);
        assert!(matches!(v.verify_id_token(&token, None, NOW), Err(AuthError::Expired)));

        // Within leeway (60s) an just-expired token still verifies.
        let mut c = claims();
        c["exp"] = serde_json::json!(NOW - 30);
        let token = sign_token(&private, header(), c);
        assert!(v.verify_id_token(&token, None, NOW).is_ok());

        let mut c = claims();
        c["sub"] = serde_json::json!("");
        let token = sign_token(&private, header(), c);
        assert!(v.verify_id_token(&token, None, NOW).is_err());

        assert!(v.verify_id_token("only.two", None, NOW).is_err());
        assert!(v.verify_id_token("a.b.c.d", None, NOW).is_err());
        assert!(v.verify_id_token("!.!.!", None, NOW).is_err());
    }

    #[test]
    fn missing_iat_and_mixed_audience_fail_closed() {
        let (private, jwks) = test_key();
        let v = verifier(&jwks);
        let mut c = claims();
        c.as_object_mut().unwrap().remove("iat");
        let token = sign_token(&private, header(), c);
        assert!(v.verify_id_token(&token, None, NOW).is_err(), "iat is required");
        let mut c = claims();
        c["aud"] = serde_json::json!(["x", 42, CLIENT_ID]);
        let token = sign_token(&private, header(), c);
        assert!(matches!(v.verify_id_token(&token, None, NOW), Err(AuthError::WrongAudience)));
        assert!(TelegramOidcVerifier::new("", CLIENT_ID, &jwks).is_err());
        assert!(TelegramOidcVerifier::new(ISSUER, "", &jwks).is_err());
        assert!(TelegramOidcVerifier::with_leeway(ISSUER, CLIENT_ID, &jwks, 3601).is_err());
    }

    #[test]
    fn jwks_leading_zero_padding_is_trimmed_and_oversize_rejected() {
        let (private, jwks) = test_key();
        let mut doc: serde_json::Value = serde_json::from_str(&jwks).unwrap();
        // Pad modulus with 3000 leading zero bytes: trimming restores it.
        let n_b64 = doc["keys"][0]["n"].as_str().unwrap().to_owned();
        let n_bytes = b64url_decode(&n_b64).unwrap();
        let mut padded = vec![0u8; 3000];
        padded.extend_from_slice(&n_bytes);
        doc["keys"][0]["n"] = serde_json::json!(b64(&padded));
        let token = sign_token(&private, header(), claims());
        assert!(verifier(&doc.to_string()).verify_id_token(&token, None, NOW).is_ok());
        // Oversized modulus (>1024 bytes after trim) rejected up front.
        doc["keys"][0]["n"] = serde_json::json!(b64(&[0xFFu8; 2048]));
        assert!(TelegramOidcVerifier::new(ISSUER, CLIENT_ID, &doc.to_string()).is_err());
    }

    #[test]
    fn jwks_shape_validation() {
        assert!(TelegramOidcVerifier::new(ISSUER, CLIENT_ID, "{}").is_err());
        assert!(TelegramOidcVerifier::new(ISSUER, CLIENT_ID, "{\"keys\":[]}").is_err());
        assert!(TelegramOidcVerifier::new(
            ISSUER,
            CLIENT_ID,
            "{\"keys\":[{\"kid\":\"k\",\"kty\":\"EC\",\"n\":\"AA\",\"e\":\"AQAB\"}]}"
        )
        .is_err());
        assert!(TelegramOidcVerifier::new(ISSUER, CLIENT_ID, "not json").is_err());
    }

    #[test]
    fn oversized_inputs_are_capped_before_decode() {
        // Audit B8-D01: lengths are bounded before materialising decoded
        // keys/tokens, not only after trimming.
        let (_private, jwks) = test_key();
        let mut doc: serde_json::Value = serde_json::from_str(&jwks).unwrap();
        let n_b64 = doc["keys"][0]["n"].as_str().unwrap().to_owned();
        let n_bytes = b64url_decode(&n_b64).unwrap();
        // Absurd zero padding (9000 bytes) exceeds the pre-decode cap even
        // though trimming would restore the modulus.
        let mut padded = vec![0u8; 9000];
        padded.extend_from_slice(&n_bytes);
        doc["keys"][0]["n"] = serde_json::json!(b64(&padded));
        assert!(TelegramOidcVerifier::new(ISSUER, CLIENT_ID, &doc.to_string()).is_err());

        // Oversized JWKS document as a whole.
        let mut big_doc = doc.clone();
        big_doc["keys"][0]["kid"] = serde_json::json!("k".repeat(300_000));
        assert!(TelegramOidcVerifier::new(ISSUER, CLIENT_ID, &big_doc.to_string()).is_err());

        // Oversized id_token is rejected before segment decoding.
        let (private, jwks) = test_key();
        let v = verifier(&jwks);
        let mut c = claims();
        c["name"] = serde_json::json!("x".repeat(20_000));
        let token = sign_token(&private, header(), c);
        assert!(token.len() > 16_384);
        assert!(matches!(v.verify_id_token(&token, None, NOW), Err(AuthError::MalformedInput(_))));
    }

    #[test]
    fn weak_rsa_parameters_are_rejected() {
        // Audit B8-D02: minimum modulus size and sane exponent sanity.
        let (_private, jwks) = test_key();
        let base: serde_json::Value = serde_json::from_str(&jwks).unwrap();

        // 1024-bit modulus (top bit set, 128 bytes) rejected.
        let mut doc = base.clone();
        doc["keys"][0]["n"] = serde_json::json!(b64(&[0xFFu8; 128]));
        assert!(TelegramOidcVerifier::new(ISSUER, CLIENT_ID, &doc.to_string()).is_err());

        // Exponent 1 (identity) and even exponent rejected.
        let mut doc = base.clone();
        doc["keys"][0]["e"] = serde_json::json!(b64(&[1u8]));
        assert!(TelegramOidcVerifier::new(ISSUER, CLIENT_ID, &doc.to_string()).is_err());
        let mut doc = base.clone();
        doc["keys"][0]["e"] = serde_json::json!(b64(&[4u8]));
        assert!(TelegramOidcVerifier::new(ISSUER, CLIENT_ID, &doc.to_string()).is_err());

        // Exponent 3 with a real 2048-bit modulus still constructs.
        let mut doc = base.clone();
        doc["keys"][0]["e"] = serde_json::json!(b64(&[3u8]));
        assert!(TelegramOidcVerifier::new(ISSUER, CLIENT_ID, &doc.to_string()).is_ok());
    }

    #[test]
    fn trait_verify_uses_no_nonce_expectation() {
        let (private, jwks) = test_key();
        let token = sign_token(&private, header(), claims());
        let identity = IdentityProvider::<str>::verify(&verifier(&jwks), &token, NOW).unwrap();
        assert_eq!(identity.subject, "777000111");
        assert_eq!(IdentityProvider::<str>::provider_id(&verifier(&jwks)), "telegram-oidc");
    }
}
