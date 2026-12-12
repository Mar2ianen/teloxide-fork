//! Axum HTTP adapter over the [`OAuthServer`] core (feature
//! `axum-adapter`).
//!
//! Routes (all transport policy-free; the core enforces protocol rules):
//! - `GET /.well-known/openid-configuration` and `GET
//!   /.well-known/oauth-authorization-server` — discovery metadata (RFC 8414 /
//!   OIDC Discovery);
//! - `POST /register` — dynamic client registration (RFC 7591), 201;
//! - `GET /authorize` — authorization step; the authenticated identity must be
//!   supplied by consumer middleware as an [`AuthenticatedIdentity`] axum
//!   `Extension` (absent ⇒ 401);
//! - `POST /token` — `authorization_code` and `refresh_token` grants
//!   (form-encoded, `client_secret_post` / public-client auth);
//! - `POST /revoke` — RFC 7009 revocation;
//! - `GET /.well-known/oauth-protected-resource` — protected-resource metadata
//!   (RFC 9728) for the resource id given to [`router`];
//! - `POST /bot/begin`, `GET /bot/result` — bot-confirmation browser side.
//!   Confirming stays consumer-side: the bot handler verifies the Telegram
//!   proof itself and calls `confirm_bot_authorization` on the core directly;
//!   this adapter never accepts a caller-asserted identity over HTTP.
//!
//! Resource servers should use [`authenticate_bearer`] (or read the
//! metadata endpoints) instead of re-implementing token checks.

use std::sync::Arc;

use axum::{
    extract::{Extension, Form, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Json, Redirect, Response},
    routing::{get, post},
    Router,
};
use serde::{Deserialize, Serialize};
use teloxide_storage::v2::{KvStorage, StorageError, VersionedStorage};

use crate::{
    error::OAuthError,
    identity::AuthenticatedIdentity,
    oauth::{
        AuthorizeRequest, BotAuthorizationStarted, BotAuthorizationStatus, CodeExchangeRequest,
        OAuthServer, RefreshRequest, RegisterClientRequest, RevokeRequest, TokenPair,
    },
};

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// RFC 6749 error body. Descriptions are static strings from the core
/// error type; storage internals are never echoed on 500s.
#[derive(Serialize)]
pub struct ErrorBody {
    pub error: &'static str,
    pub error_description: String,
}

fn oauth_error_response(err: OAuthError) -> Response {
    let status = match &err {
        OAuthError::InvalidClient => StatusCode::UNAUTHORIZED,
        OAuthError::MalformedStoredRecord => StatusCode::INTERNAL_SERVER_ERROR,
        #[cfg(feature = "storage")]
        OAuthError::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::BAD_REQUEST,
    };
    let description = match &err {
        OAuthError::MalformedStoredRecord => "server_error".to_owned(),
        #[cfg(feature = "storage")]
        OAuthError::Storage(_) => "server_error".to_owned(),
        other => other.to_string(),
    };
    (status, Json(ErrorBody { error: err.code(), error_description: description })).into_response()
}

/// Rejection produced by [`authenticate_bearer`].
#[derive(Clone, Debug)]
pub struct BearerRejection {
    pub status: StatusCode,
    pub error: &'static str,
}

impl IntoResponse for BearerRejection {
    fn into_response(self) -> Response {
        let mut response = (
            self.status,
            Json(ErrorBody { error: self.error, error_description: "invalid_token".to_owned() }),
        )
            .into_response();
        if let Ok(value) =
            header::HeaderValue::from_str(&format!("Bearer error=\"{}\"", self.error))
        {
            response.headers_mut().insert(header::WWW_AUTHENTICATE, value);
        }
        response
    }
}

/// Validates an `Authorization: Bearer …` header against the core and
/// returns the validated access. Resource servers call this (or map it
/// into their own extractor/middleware) per request.
pub async fn authenticate_bearer<S>(
    server: &OAuthServer<S>,
    headers: &HeaderMap,
    required_scope: Option<&str>,
    resource: Option<&str>,
) -> Result<crate::oauth::ValidatedAccess, BearerRejection>
where
    S: KvStorage<Error = StorageError> + VersionedStorage<Error = StorageError>,
{
    let reject = |error: &'static str| BearerRejection { status: StatusCode::UNAUTHORIZED, error };
    let raw = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| reject("invalid_request"))?;
    let token = raw.strip_prefix("Bearer ").ok_or_else(|| reject("invalid_request"))?;
    if token.is_empty() || token.chars().any(char::is_whitespace) {
        return Err(reject("invalid_request"));
    }
    server.validate_access(token, required_scope, resource, now_unix()).await.map_err(|err| {
        match err {
            OAuthError::InvalidScope => {
                BearerRejection { status: StatusCode::FORBIDDEN, error: "insufficient_scope" }
            }
            _ => reject("invalid_token"),
        }
    })
}

#[derive(Debug, Deserialize)]
pub struct RegisterJson {
    pub redirect_uris: Vec<String>,
    pub grant_types: Vec<String>,
    pub scopes: String,
    #[serde(default)]
    pub confidential: bool,
}

#[derive(Debug, Deserialize)]
pub struct AuthorizeQuery {
    pub client_id: String,
    pub redirect_uri: String,
    pub scope: String,
    #[serde(default)]
    pub state: Option<String>,
    pub code_challenge: String,
    pub code_challenge_method: String,
    #[serde(default)]
    pub resource: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct TokenForm {
    pub grant_type: String,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub redirect_uri: Option<String>,
    #[serde(default)]
    pub code_verifier: Option<String>,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub client_id: Option<String>,
    #[serde(default)]
    pub client_secret: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RevokeForm {
    pub token: String,
    #[serde(default)]
    pub client_id: Option<String>,
    #[serde(default)]
    pub client_secret: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct BotResultQuery {
    pub authorize_id: String,
}

fn into_authorize_request(q: AuthorizeQuery) -> AuthorizeRequest {
    AuthorizeRequest {
        client_id: q.client_id,
        redirect_uri: q.redirect_uri,
        scope: q.scope,
        state: q.state,
        code_challenge: q.code_challenge,
        code_challenge_method: q.code_challenge_method,
        resource: q.resource,
    }
}

async fn discovery<S>(State(server): State<Arc<OAuthServer<S>>>) -> Json<serde_json::Value>
where
    S: KvStorage<Error = StorageError> + VersionedStorage<Error = StorageError>,
{
    Json(server.discovery_metadata())
}

async fn protected_resource_meta<S>(
    State(server): State<Arc<OAuthServer<S>>>,
    Extension(resource): Extension<String>,
) -> Json<serde_json::Value>
where
    S: KvStorage<Error = StorageError> + VersionedStorage<Error = StorageError>,
{
    Json(server.protected_resource_metadata(&resource))
}

async fn register<S>(
    State(server): State<Arc<OAuthServer<S>>>,
    Json(body): Json<RegisterJson>,
) -> Response
where
    S: KvStorage<Error = StorageError> + VersionedStorage<Error = StorageError>,
{
    match server
        .register_client(
            RegisterClientRequest {
                redirect_uris: body.redirect_uris,
                grant_types: body.grant_types,
                scopes: body.scopes,
                confidential: body.confidential,
            },
            now_unix(),
        )
        .await
    {
        Ok(registered) => (StatusCode::CREATED, Json(registered)).into_response(),
        Err(err) => oauth_error_response(err),
    }
}

async fn authorize<S>(
    State(server): State<Arc<OAuthServer<S>>>,
    identity: Option<Extension<AuthenticatedIdentity>>,
    Query(query): Query<AuthorizeQuery>,
) -> Response
where
    S: KvStorage<Error = StorageError> + VersionedStorage<Error = StorageError>,
{
    let Some(Extension(identity)) = identity else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(ErrorBody {
                error: "login_required",
                error_description: "login_required".to_owned(),
            }),
        )
            .into_response();
    };
    let state = query.state.clone();
    let redirect_uri = query.redirect_uri.clone();
    match server.authorize(into_authorize_request(query), &identity, now_unix()).await {
        Ok(code) => {
            let mut url = format!("{redirect_uri}?code={code}");
            if let Some(state) = state {
                url.push_str(&format!("&state={state}"));
            }
            Redirect::to(&url).into_response()
        }
        Err(err) => oauth_error_response(err),
    }
}

fn token_pair_json(pair: TokenPair) -> serde_json::Value {
    let mut body = serde_json::json!({
        "access_token": pair.access_token,
        "token_type": pair.token_type,
        "expires_in": pair.expires_in,
        "scope": pair.scope,
    });
    if let Some(refresh) = pair.refresh_token {
        body["refresh_token"] = serde_json::Value::String(refresh);
    }
    body
}

async fn token<S>(
    State(server): State<Arc<OAuthServer<S>>>,
    Form(form): Form<TokenForm>,
) -> Response
where
    S: KvStorage<Error = StorageError> + VersionedStorage<Error = StorageError>,
{
    let (client_id, client_secret) = match form.client_id {
        Some(id) => (id, form.client_secret),
        None => {
            return oauth_error_response(OAuthError::InvalidClient);
        }
    };
    let result = match form.grant_type.as_str() {
        "authorization_code" => {
            let (Some(code), Some(redirect_uri), Some(code_verifier)) =
                (form.code, form.redirect_uri, form.code_verifier)
            else {
                return oauth_error_response(OAuthError::InvalidRequest(
                    "code, redirect_uri and code_verifier are required",
                ));
            };
            server
                .exchange_code(
                    CodeExchangeRequest {
                        code,
                        redirect_uri,
                        code_verifier,
                        client_id,
                        client_secret,
                    },
                    now_unix(),
                )
                .await
        }
        "refresh_token" => match form.refresh_token {
            Some(refresh_token) => {
                server
                    .refresh(RefreshRequest { refresh_token, client_id, client_secret }, now_unix())
                    .await
            }
            None => {
                return oauth_error_response(OAuthError::InvalidRequest(
                    "refresh_token is required",
                ));
            }
        },
        _ => return oauth_error_response(OAuthError::UnsupportedGrantType),
    };
    match result {
        Ok(pair) => Json(token_pair_json(pair)).into_response(),
        Err(err) => oauth_error_response(err),
    }
}

async fn revoke<S>(
    State(server): State<Arc<OAuthServer<S>>>,
    Form(form): Form<RevokeForm>,
) -> Response
where
    S: KvStorage<Error = StorageError> + VersionedStorage<Error = StorageError>,
{
    let Some(client_id) = form.client_id else {
        return oauth_error_response(OAuthError::InvalidClient);
    };
    match server
        .revoke(
            RevokeRequest { token: form.token, client_id, client_secret: form.client_secret },
            now_unix(),
        )
        .await
    {
        Ok(()) => StatusCode::OK.into_response(),
        Err(err) => oauth_error_response(err),
    }
}

async fn bot_begin<S>(
    State(server): State<Arc<OAuthServer<S>>>,
    Json(body): Json<AuthorizeQuery>,
) -> Response
where
    S: KvStorage<Error = StorageError> + VersionedStorage<Error = StorageError>,
{
    match server.begin_bot_authorization(into_authorize_request(body), now_unix()).await {
        Ok(BotAuthorizationStarted { confirmation_code, authorize_id }) => {
            Json(serde_json::json!({
                "authorize_id": authorize_id,
                "confirmation_code": confirmation_code,
            }))
            .into_response()
        }
        Err(err) => oauth_error_response(err),
    }
}

async fn bot_result<S>(
    State(server): State<Arc<OAuthServer<S>>>,
    Query(query): Query<BotResultQuery>,
) -> Response
where
    S: KvStorage<Error = StorageError> + VersionedStorage<Error = StorageError>,
{
    match server.bot_authorization_result(&query.authorize_id, now_unix()).await {
        Ok(BotAuthorizationStatus::Pending) => {
            Json(serde_json::json!({ "status": "pending" })).into_response()
        }
        Ok(BotAuthorizationStatus::Ready { code }) => {
            Json(serde_json::json!({ "status": "ready", "code": code })).into_response()
        }
        Ok(BotAuthorizationStatus::Consumed) => {
            Json(serde_json::json!({ "status": "consumed" })).into_response()
        }
        Ok(BotAuthorizationStatus::Expired) => {
            Json(serde_json::json!({ "status": "expired" })).into_response()
        }
        Ok(BotAuthorizationStatus::Unknown) => {
            Json(serde_json::json!({ "status": "unknown" })).into_response()
        }
        Err(err) => oauth_error_response(err),
    }
}

/// Builds the OAuth AS router. `protected_resource` is the resource
/// identifier this server's tokens are bound to (RFC 9728 metadata);
/// pass the empty string when tokens are issued unbound.
pub fn router<S>(server: Arc<OAuthServer<S>>, protected_resource: &str) -> Router<()>
where
    S: KvStorage<Error = StorageError> + VersionedStorage<Error = StorageError>,
{
    Router::new()
        .route("/.well-known/openid-configuration", get(discovery::<S>))
        .route("/.well-known/oauth-authorization-server", get(discovery::<S>))
        .route("/.well-known/oauth-protected-resource", get(protected_resource_meta::<S>))
        .route("/register", post(register::<S>))
        .route("/authorize", get(authorize::<S>))
        .route("/token", post(token::<S>))
        .route("/revoke", post(revoke::<S>))
        .route("/bot/begin", post(bot_begin::<S>))
        .route("/bot/result", get(bot_result::<S>))
        .layer(Extension(protected_resource.to_owned()))
        .with_state::<()>(server)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::AuthenticatedIdentity;
    use axum::{body::Body, http::Request};
    use teloxide_storage::v2::{InMemKvStorage, Scope};
    use tower::ServiceExt as _;

    type TestServer = OAuthServer<InMemKvStorage>;

    fn test_server() -> Arc<TestServer> {
        Arc::new(OAuthServer::new(
            InMemKvStorage::new(),
            Scope::new("axum-test").unwrap(),
            crate::oauth::OAuthConfig {
                issuer: "https://auth.example.com".to_owned(),
                supported_scopes: vec!["read".to_owned()],
                allow_public_clients: true,
                ..Default::default()
            },
        ))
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

    async fn body_json(resp: Response) -> serde_json::Value {
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)
    }

    #[tokio::test]
    async fn full_http_flow_register_authorize_token_revoke() {
        let server = test_server();
        let app = router(server.clone(), "mcp").layer(Extension(identity()));

        // Discovery.
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/.well-known/oauth-authorization-server")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let meta = body_json(resp).await;
        assert_eq!(meta["issuer"], "https://auth.example.com");
        assert_eq!(meta["token_endpoint_auth_methods_supported"][1], "none");

        // Protected-resource metadata.
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/.well-known/oauth-protected-resource")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let prm = body_json(resp).await;
        assert_eq!(prm["resource"], "mcp");

        // DCR (public client).
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/register")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::to_vec(&serde_json::json!({
                            "redirect_uris": ["https://app.example.com/cb"],
                            "grant_types": ["authorization_code", "refresh_token"],
                            "scopes": "read",
                            "confidential": false
                        }))
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CREATED);
        let registered = body_json(resp).await;
        let client_id = registered["client_id"].as_str().unwrap().to_owned();

        // Authorize (identity extension present) -> redirect with code.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let challenge = {
            use base64::Engine as _;
            use sha2::{Digest, Sha256};
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(Sha256::digest(verifier.as_bytes()))
        };
        let uri = format!(
            "/authorize?client_id={client_id}&redirect_uri=https%3A%2F%2Fapp.example.com%2Fcb&\
             scope=read&state=xyz&code_challenge={challenge}&code_challenge_method=S256&\
             resource=mcp"
        );
        let resp = app
            .clone()
            .oneshot(Request::builder().uri(&uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert!(resp.status().is_redirection(), "status={}", resp.status());
        let location = resp.headers()[axum::http::header::LOCATION].to_str().unwrap().to_owned();
        assert!(location.starts_with("https://app.example.com/cb?code="), "{location}");
        assert!(location.contains("&state=xyz"), "{location}");
        let code = location.split("code=").nth(1).unwrap().split('&').next().unwrap().to_owned();

        // Token exchange (form).
        let form = format!(
            "grant_type=authorization_code&code={code}&redirect_uri=https%3A%2F%2Fapp.example.com%\
             2Fcb&code_verifier={verifier}&client_id={client_id}"
        );
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/token")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from(form))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let tokens = body_json(resp).await;
        let access = tokens["access_token"].as_str().unwrap().to_owned();
        let refresh = tokens["refresh_token"].as_str().unwrap().to_owned();

        // Bearer helper accepts, wrong scope rejects as insufficient_scope.
        let mut headers = HeaderMap::new();
        headers.insert(header::AUTHORIZATION, format!("Bearer {access}").parse().unwrap());
        let ok = authenticate_bearer(server.as_ref(), &headers, Some("read"), Some("mcp"))
            .await
            .unwrap();
        assert_eq!(ok.principal.id.subject, "42");
        let rej = authenticate_bearer(server.as_ref(), &headers, Some("write"), Some("mcp"))
            .await
            .unwrap_err();
        assert_eq!(rej.status, StatusCode::FORBIDDEN);
        let rej =
            authenticate_bearer(server.as_ref(), &HeaderMap::new(), None, None).await.unwrap_err();
        assert_eq!(rej.status, StatusCode::UNAUTHORIZED);

        // Refresh rotation over HTTP, then revoke the new refresh token.
        let form =
            format!("grant_type=refresh_token&refresh_token={refresh}&client_id={client_id}");
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/token")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from(form))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let tokens2 = body_json(resp).await;
        let refresh2 = tokens2["refresh_token"].as_str().unwrap().to_owned();
        let form = format!("token={refresh2}&client_id={client_id}");
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/revoke")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from(form))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let access2 = tokens2["access_token"].as_str().unwrap().to_owned();
        let mut headers2 = HeaderMap::new();
        headers2.insert(header::AUTHORIZATION, format!("Bearer {access2}").parse().unwrap());
        assert!(authenticate_bearer(server.as_ref(), &headers2, Some("read"), Some("mcp"))
            .await
            .is_err());
    }

    #[tokio::test]
    async fn authorize_without_identity_extension_is_401() {
        let server = test_server();
        let app = router(server, "mcp");
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/authorize?client_id=x&redirect_uri=https://app.example.com/cb&scope=read&code_challenge=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&code_challenge_method=S256")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn bot_begin_and_result_roundtrip() {
        let server = test_server();
        let app = router(server.clone(), "mcp");
        // Register + begin via HTTP.
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/register")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::to_vec(&serde_json::json!({
                            "redirect_uris": ["https://app.example.com/cb"],
                            "grant_types": ["authorization_code"],
                            "scopes": "read",
                            "confidential": false
                        }))
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let registered = body_json(resp).await;
        let client_id = registered["client_id"].as_str().unwrap().to_owned();
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let challenge = {
            use base64::Engine as _;
            use sha2::{Digest, Sha256};
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(Sha256::digest(verifier.as_bytes()))
        };
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/bot/begin")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::to_vec(&serde_json::json!({
                            "client_id": client_id,
                            "redirect_uri": "https://app.example.com/cb",
                            "scope": "read",
                            "code_challenge": challenge,
                            "code_challenge_method": "S256",
                            "resource": "mcp"
                        }))
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let started = body_json(resp).await;
        let authorize_id = started["authorize_id"].as_str().unwrap().to_owned();
        let confirmation_code = started["confirmation_code"].as_str().unwrap().to_owned();

        // Pending before confirm.
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/bot/result?authorize_id={authorize_id}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(body_json(resp).await["status"], "pending");

        // Consumer-side confirm (bot handler calls the core directly).
        server
            .confirm_bot_authorization(&authorize_id, &confirmation_code, identity(), now_unix())
            .await
            .unwrap();

        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/bot/result?authorize_id={authorize_id}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let ready = body_json(resp).await;
        assert_eq!(ready["status"], "ready");
        assert!(!ready["code"].as_str().unwrap().is_empty());

        // Take-once: second poll is consumed.
        let resp = app
            .oneshot(
                Request::builder()
                    .uri(format!("/bot/result?authorize_id={authorize_id}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(body_json(resp).await["status"], "consumed");
    }
}
