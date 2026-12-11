# teloxide-auth

Authentication and OAuth primitives for teloxide applications.

- **Identity providers** produce an `AuthenticatedIdentity` from
  provider-specific proof: Telegram Login widget (legacy), Telegram Mini App
  `initData`, bot confirmation codes, and generic external identities.
  Verification is fail-closed (signature, freshness, audience checks).
- **Principal** is the authenticated subject (`provider + subject`);
  authorization (scopes/grants) is a consumer-implemented contract on top —
  this crate never grants implicitly (empty scope grants nothing).
- **OAuth2 authorization server core** (opt-in `storage` feature): strict
  dynamic client registration, authorization codes with mandatory PKCE
  S256, refresh-token rotation with family reuse detection, RFC 7009
  revocation, resource-bound access tokens (RFC 8707), discovery and
  protected-resource metadata (RFC 8414/9728) — all persisted over
  `teloxide-storage` V2 contracts with atomic single-use semantics.
- Downstream credentials follow the broker pattern: client tokens are
  never passed through; consumers exchange a validated principal for their
  own per-principal credentials.

The core is transport- and database-independent; optional `axum`/`rmcp`
adapters are planned follow-ups.
