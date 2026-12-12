//! RMCP adapter (feature `rmcp-adapter`): bearer-token gate in front of
//! an RMCP streamable-HTTP service.
//!
//! [`BearerAuthLayer`] wraps any tower service speaking
//! `Request<axum::body::Body> -> Response<axum::body::Body>` — in
//! particular `rmcp`'s `StreamableHttpService` — validates the
//! `Authorization: Bearer …` header against the [`OAuthServer`] core,
//! and on success inserts the [`ValidatedAccess`] into the request
//! extensions (visible to the MCP handler via RMCP's request context).
//! Rejections carry a `WWW-Authenticate` challenge (including
//! `resource_metadata` when configured, per RFC 9728) with an empty
//! body — inner services use heterogeneous body types with no common
//! bytes constructor — and the inner MCP service is never invoked.
//! The inner service must be clone-per-call safe (RMCP's
//! `StreamableHttpService` is); transport rate limiting remains the
//! consumer's job, as with the core.
//!
//! Wiring sketch:
//! ```ignore
//! let mcp = StreamableHttpService::new(...);
//! let protected = mcp.layer(BearerAuthLayer::new(server, Some("read"), Some("mcp"), Some(prm_url)));
//! axum::Router::new().route_service("/mcp", protected)
//! ```
//!
//! This layer is transport-level: tool-level authorization (which tools
//! a principal may call) stays with the consumer's MCP handler, which
//! can read the `ValidatedAccess` extension.

use std::{
    convert::Infallible,
    future::Future,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};

use axum::http::{header, HeaderValue, Request, Response, StatusCode};
use teloxide_storage::v2::{KvStorage, StorageError, VersionedStorage};
use tower::{Layer, Service};

use crate::{
    error::OAuthError,
    now_unix,
    oauth::{OAuthServer, ValidatedAccess},
};

/// Tower layer gating an inner service behind bearer-token validation.
pub struct BearerAuthLayer<S> {
    server: Arc<OAuthServer<S>>,
    required_scope: Option<String>,
    resource: Option<String>,
    resource_metadata_url: Option<String>,
}

impl<S> Clone for BearerAuthLayer<S> {
    fn clone(&self) -> Self {
        Self {
            server: self.server.clone(),
            required_scope: self.required_scope.clone(),
            resource: self.resource.clone(),
            resource_metadata_url: self.resource_metadata_url.clone(),
        }
    }
}

impl<S> BearerAuthLayer<S>
where
    S: KvStorage<Error = StorageError> + VersionedStorage<Error = StorageError>,
{
    pub fn new(
        server: Arc<OAuthServer<S>>,
        required_scope: Option<&str>,
        resource: Option<&str>,
        resource_metadata_url: Option<&str>,
    ) -> Self {
        Self {
            server,
            required_scope: required_scope.map(ToOwned::to_owned),
            resource: resource.map(ToOwned::to_owned),
            // Interpolated into a WWW-Authenticate quoted-string: drop
            // values not safe to quote verbatim (quotes, commas, controls).
            resource_metadata_url: resource_metadata_url
                .filter(|url| !url.bytes().any(|b| matches!(b, b'"' | b',' | 0x00..=0x1f | 0x7f)))
                .map(ToOwned::to_owned),
        }
    }
}

impl<S, Inner> Layer<Inner> for BearerAuthLayer<S>
where
    S: KvStorage<Error = StorageError> + VersionedStorage<Error = StorageError>,
{
    type Service = BearerAuthService<S, Inner>;

    fn layer(&self, inner: Inner) -> Self::Service {
        BearerAuthService { inner, layer: self.clone() }
    }
}

pub struct BearerAuthService<S, Inner> {
    inner: Inner,
    layer: BearerAuthLayer<S>,
}

impl<S, Inner: Clone> Clone for BearerAuthService<S, Inner> {
    fn clone(&self) -> Self {
        Self { inner: self.inner.clone(), layer: self.layer.clone() }
    }
}

fn rejection<RespBody>(
    status: StatusCode,
    error: &str,
    resource_metadata: Option<&str>,
) -> Response<RespBody>
where
    RespBody: Default,
{
    let challenge = match resource_metadata {
        Some(url) => format!("Bearer error=\"{error}\", resource_metadata=\"{url}\""),
        None => format!("Bearer error=\"{error}\""),
    };
    // Body stays empty: inner services use heterogeneous body types
    // (axum Body, http-body-util BoxBody, ...) with no common
    // bytes-constructor; status + WWW-Authenticate carry the semantics.
    let mut response = Response::new(RespBody::default());
    *response.status_mut() = status;
    if let Ok(value) = HeaderValue::from_str(&challenge) {
        response.headers_mut().insert(header::WWW_AUTHENTICATE, value);
    }
    response
}

impl<S, Inner, ReqBody, RespBody> Service<Request<ReqBody>> for BearerAuthService<S, Inner>
where
    S: KvStorage<Error = StorageError> + VersionedStorage<Error = StorageError>,
    Inner: Service<Request<ReqBody>, Response = Response<RespBody>, Error = Infallible>
        + Clone
        + Send
        + 'static,
    Inner::Future: Send + 'static,
    RespBody: Default + Send + 'static,
    ReqBody: Send + 'static,
{
    type Response = Response<RespBody>;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Response<RespBody>, Infallible>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, mut req: Request<ReqBody>) -> Self::Future {
        let layer = self.layer.clone();
        let mut inner = self.inner.clone();
        Box::pin(async move {
            let token = if req.headers().get_all(header::AUTHORIZATION).iter().count() == 1 {
                req.headers()
                    .get(header::AUTHORIZATION)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|raw| raw.split_once(' '))
                    .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("Bearer"))
                    .map(|(_, rest)| rest.trim_start())
                    .filter(|t| !t.is_empty() && !t.chars().any(char::is_whitespace))
                    .map(ToOwned::to_owned)
            } else {
                None
            };
            let Some(token) = token else {
                return Ok(rejection(
                    StatusCode::UNAUTHORIZED,
                    "invalid_request",
                    layer.resource_metadata_url.as_deref(),
                ));
            };
            let validated: ValidatedAccess = match layer
                .server
                .validate_access(
                    &token,
                    layer.required_scope.as_deref(),
                    layer.resource.as_deref(),
                    now_unix(),
                )
                .await
            {
                Ok(validated) => validated,
                Err(OAuthError::InvalidScope) => {
                    return Ok(rejection(
                        StatusCode::FORBIDDEN,
                        "insufficient_scope",
                        layer.resource_metadata_url.as_deref(),
                    ));
                }
                Err(_) => {
                    return Ok(rejection(
                        StatusCode::UNAUTHORIZED,
                        "invalid_token",
                        layer.resource_metadata_url.as_deref(),
                    ));
                }
            };
            req.extensions_mut().insert(validated);
            inner.call(req).await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        identity::AuthenticatedIdentity,
        oauth::{AuthorizeRequest, CodeExchangeRequest, OAuthConfig, RegisterClientRequest},
    };
    use axum::body::Body;
    use sha2::{Digest, Sha256};
    use teloxide_storage::v2::{InMemKvStorage, Scope};
    use tower::ServiceExt as _;

    type TestServer = OAuthServer<InMemKvStorage>;

    async fn mint_token(server: &TestServer, resource: Option<&str>) -> (String, String) {
        let client = server
            .register_client(
                RegisterClientRequest {
                    redirect_uris: vec!["https://app.example.com/cb".to_owned()],
                    grant_types: vec!["authorization_code".to_owned(), "refresh_token".to_owned()],
                    scopes: "read write".to_owned(),
                    confidential: true,
                },
                now_unix(),
            )
            .await
            .unwrap();
        let secret = client.client_secret.clone().unwrap();
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        use base64::Engine as _;
        let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(Sha256::digest(verifier.as_bytes()));
        let identity = AuthenticatedIdentity {
            provider: "telegram-widget".to_owned(),
            subject: "42".to_owned(),
            display_name: Some("Ada".to_owned()),
            username: None,
            auth_time_unix: now_unix(),
        };
        let code = server
            .authorize(
                AuthorizeRequest {
                    client_id: client.client_id.clone(),
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    scope: "read".to_owned(),
                    state: None,
                    code_challenge: challenge,
                    code_challenge_method: "S256".to_owned(),
                    resource: resource.map(ToOwned::to_owned),
                },
                &identity,
                now_unix(),
            )
            .await
            .unwrap();
        let pair = server
            .exchange_code(
                CodeExchangeRequest {
                    code,
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    code_verifier: verifier.to_owned(),
                    client_id: client.client_id.clone(),
                    client_secret: Some(secret),
                },
                now_unix(),
            )
            .await
            .unwrap();
        (pair.access_token, client.client_id)
    }

    fn test_server() -> Arc<TestServer> {
        Arc::new(OAuthServer::new(
            InMemKvStorage::new(),
            Scope::new("rmcp-test").unwrap(),
            OAuthConfig {
                issuer: "https://auth.example.com".to_owned(),
                supported_scopes: vec!["read".to_owned(), "write".to_owned()],
                ..Default::default()
            },
        ))
    }

    /// Dummy inner service: echoes whether a validated principal was
    /// injected into extensions, and its subject.
    #[allow(
        clippy::type_complexity,
        reason = "test double spelling out the concrete tower service signature"
    )]
    fn dummy_inner() -> impl Service<
        Request<Body>,
        Response = Response<Body>,
        Error = Infallible,
        Future = Pin<Box<dyn Future<Output = Result<Response<Body>, Infallible>> + Send>>,
    > + Clone
           + Send
           + 'static {
        tower::service_fn(|req: Request<Body>| {
            Box::pin(async move {
                let subject = req
                    .extensions()
                    .get::<ValidatedAccess>()
                    .map(|v| v.principal.id.subject.clone())
                    .unwrap_or_default();
                Ok::<_, Infallible>(Response::new(Body::from(format!("inner:{subject}"))))
            })
                as Pin<Box<dyn Future<Output = Result<Response<Body>, Infallible>> + Send>>
        })
    }

    fn request_with(token: Option<&str>) -> Request<Body> {
        let mut builder = Request::builder().method("POST").uri("/mcp");
        if let Some(token) = token {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        builder.body(Body::empty()).unwrap()
    }

    #[tokio::test]
    async fn gate_rejects_missing_bad_and_wrong_scope_and_admits_valid() {
        let server = test_server();
        let (access, _client_id) = mint_token(server.as_ref(), Some("mcp")).await;
        let layer = BearerAuthLayer::new(
            server.clone(),
            Some("read"),
            Some("mcp"),
            Some("https://auth.example.com/.well-known/oauth-protected-resource"),
        );
        let svc = layer.layer(dummy_inner());

        // No header -> 401 with Bearer challenge incl. resource_metadata.
        let resp = svc.clone().oneshot(request_with(None)).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        let challenge = resp.headers()[header::WWW_AUTHENTICATE].to_str().unwrap().to_owned();
        assert!(challenge.contains("Bearer"), "{challenge}");
        assert!(challenge.contains("resource_metadata="), "{challenge}");

        // Garbage token -> 401 invalid_token.
        let resp = svc.clone().oneshot(request_with(Some("nope"))).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

        // Valid token, wrong required scope -> 403 insufficient_scope.
        let layer2 = BearerAuthLayer::new(server.clone(), Some("admin"), Some("mcp"), None);
        let resp = layer2.layer(dummy_inner()).oneshot(request_with(Some(&access))).await.unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);

        // Valid token + scope + resource -> inner runs and sees principal.
        let resp = svc.oneshot(request_with(Some(&access))).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        assert_eq!(String::from_utf8_lossy(&bytes), "inner:42");
    }

    #[tokio::test]
    async fn unbound_token_rejected_when_layer_requires_resource() {
        let server = test_server();
        let (access, _) = mint_token(server.as_ref(), None).await;
        let layer = BearerAuthLayer::new(server, Some("read"), Some("mcp"), None);
        let resp = layer.layer(dummy_inner()).oneshot(request_with(Some(&access))).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn wraps_real_rmcp_streamable_http_service() {
        use rmcp::{
            transport::streamable_http_server::{
                session::local::LocalSessionManager, StreamableHttpServerConfig,
                StreamableHttpService,
            },
            ServerHandler,
        };

        #[derive(Clone)]
        struct DummyHandler;
        impl ServerHandler for DummyHandler {}

        let server = test_server();
        let (access, _) = mint_token(server.as_ref(), Some("mcp")).await;
        let mcp = StreamableHttpService::new(
            || Ok(DummyHandler),
            Arc::new(LocalSessionManager::default()),
            StreamableHttpServerConfig::default(),
        );
        let layer = BearerAuthLayer::new(server, Some("read"), Some("mcp"), None);
        let protected = layer.layer(mcp);

        // No token: gate rejects before MCP handling.
        let resp = protected.clone().oneshot(request_with(None)).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

        // With a valid token the request reaches the MCP service (an
        // empty-body POST is not a valid initialize, but it is handled
        // by MCP — i.e. not 401 from our gate).
        let resp = protected.oneshot(request_with(Some(&access))).await.unwrap();
        assert_ne!(resp.status(), StatusCode::UNAUTHORIZED);
    }
}
