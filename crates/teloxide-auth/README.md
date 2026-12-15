# teloxide-auth

Authentication and OAuth primitives for teloxide applications.

- **Identity providers** produce an `AuthenticatedIdentity` from
  provider-specific proof: Telegram Login widget (legacy), Telegram Mini App
  `initData`, Telegram OIDC `id_token`s (opt-in `oidc` feature: RS256-only
  verification against a consumer-supplied JWKS, issuer/audience/expiry/
  nonce checks), bot confirmation codes, and generic external identities.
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

Optional adapters sit on top of the core:

- `axum-adapter`: discovery + protected-resource metadata endpoints,
  DCR, authorize (identity via consumer auth middleware extension),
  token, revocation, bot-confirmation begin/result routes, and a
  bearer-validation helper for resource servers.
- `rmcp-adapter`: tower middleware gating an RMCP streamable-HTTP
  service behind bearer validation, injecting the validated principal
  into request extensions for the MCP handler.

The core itself remains transport- and database-independent.

## Selecting a storage backend

The OAuth core uses scoped byte KV and versioned CAS from Storage V2.
It does not require the legacy dialogue trait, a SQL dialect, leases,
or caller-controlled transactions. Use in-memory storage for disposable
tests; deployments that need tokens and grants to survive restarts must
use persistent storage. Replicas serving the same authorization server
must observe the same storage namespace and atomic CAS semantics.

## WebAssembly

On `wasm32-unknown-unknown`, the core builds with the `storage` feature
without Tokio or native drivers. Applications choose an entropy backend:
enable `wasm-js` for Web Crypto or configure their own `getrandom` backend.
The [plain-WASM control](https://github.com/Mar2ianen/teloxide-fork/tree/next/experiments/cloudflare-tokio#reproduce)
runs scope checks, an OAuth access-token lookup and Storage V2 byte/CAS
operations in Node. The control selects `wasm-js` but does not call Web
Crypto or exercise a complete OAuth flow, persistent
storage, or the Axum and RMCP adapters.

## Consumer security responsibilities

The core enforces protocol invariants (single-use codes, PKCE S256,
rotation/reuse detection, audience/scope binding, hashed secrets at rest),
but a deployment must additionally:

- **Rate-limit** the token, revoke, bot-confirm and poll endpoints at the
  transport layer. The core bounds failed PKCE attempts (3) and failed
  confirmation codes (5, then lockout), but online guessing budgets are
  the transport's job.
- **Verify the confirmer out-of-band**: `confirm_bot_authorization` trusts
  the `AuthenticatedIdentity` the consumer passes — it must come from a
  bot-side proof check (e.g. a Telegram message from that user), never
  from unauthenticated request input.
- **Call `validate_access` with `Some(resource)`** matching the token's
  bound audience; `None` accepts only unbound tokens by design.
- **Prune expired records**: this P0 core never deletes codes, confirm
  records or tokens; schedule storage-level retention per scope.
- Treat `Debug` output of request/response DTOs as safe to log: secrets
  and tokens are redacted by hand-written `Debug` impls.
