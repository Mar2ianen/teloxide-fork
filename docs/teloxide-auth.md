# teloxide-auth — design proposal

Status: proposal for maintainer review. Functional reference is the OxiSport
implementation (`oxisport-mcp` workspace: `oxisport-auth`, `oxisport-mcp`,
`tg-auth-bot`); it is a behavior reference, not an architectural template.
Nothing here changes OxiSport or NedoBot code.

## What exists in the reference (and its gaps)

OxiSport implements a hand-rolled OAuth2 authorization server on axum +
SQLite (`rusqlite`), with a Telegram bot confirmation bridge:

- Discovery document, minimal unauthenticated DCR, `GET /authorize` with
  mandatory PKCE S256, HTML/JSON poll completion, token endpoint for
  `authorization_code` + `refresh_token` with rotation. Opaque tokens hashed
  (SHA-256) at rest; authorization codes single-use.
- Bot confirmation: user opens `t.me/<bot>?start=CODE` (6-char code) or
  `/login CODE`; bot confirms via loopback endpoint guarded by a shared
  secret; downstream per-user credentials (Intervals.icu API key) are
  collected by the bot and stored server-side. The client's token is never
  forwarded downstream — the server substitutes stored per-user credentials.
  This credential-substitution shape is the right pattern to generalize.

Gaps that must not be carried over (each verified in the reference code):

- Scopes advertised but largely unenforced (only Telegram tools check);
  empty scope = unrestricted (fail-open legacy wildcard).
- `client_secret` generated, stored plaintext, never verified; DCR accepts
  any redirect URIs without validation; token endpoint auth is `none` for
  all clients.
- Authorization codes stored plaintext; telegram confirmation code is the
  PKCE-release capability (~30 bits, no throttling/lockout visible).
- No revocation or introspection endpoint; refresh rotation does not revoke
  the superseded access token; no token-family reuse detection.
- No audience/resource binding (RFC 8707), no protected-resource metadata
  (RFC 9728), no OIDC at all: no Telegram Login hash verification, no
  Mini App `initData` validation, no ID tokens/JWKS/userinfo.
- Secrets compared non-constant-time (shared secret, PKCE verifier);
  empty shared-secret env matches missing header; internal endpoints are
  secret-only (no loopback/source check) and merged onto the public router.
- No rate limiting on register/authorize/token/poll; `expires_at` not
  checked on poll peeks; `disable_allowed_hosts` on the MCP server; issuer
  defaults to http.

## Proposal: one crate, layered contracts, transport/DB-free core

Recommend a new standalone crate `teloxide-auth` (separate repo, mirroring
`teloxide-statistics` / `teloxide-antispam`), with a transport- and
database-independent core and optional adapters. Placement is a maintainer
decision; the alternative (workspace crate in teloxide-fork) is viable but
couples its release cycle to the framework.

### Core layers (no axum, no DB, no rmcp in core)

1. **Identity providers** — `IdentityProvider` trait producing an
   `AuthenticatedIdentity { provider_id, subject, claims }` from provider-
   specific input. Built-in verifiers:
   - Telegram Login widget (legacy): HMAC-SHA256 with `SHA256(bot_token)`
     key over sorted `key=value` pairs, `auth_date` freshness bound.
   - Telegram Mini App `initData`: same HMAC construction over the raw
     query string, freshness + `hash` verification, user extraction.
   - Telegram OIDC: discovery + ID-token validation (signature via JWKS,
     issuer/audience/expiry/nonce), for deployments whose Telegram client
     surface supports OIDC.
   - Bot confirmation: short-lived code bound to a pending grant, confirmed
     through a bot-side channel the consumer wires (the OxiSport loopback
     bridge generalized as a `ConfirmationChannel` trait; the crate ships
     contracts and an in-process reference, not a bot).
   - External OIDC providers via the same trait (generic discovery/JWKS).
   All verifiers fail closed: missing signature, stale `auth_date`,
   wrong audience/issuer, unknown key id ⇒ rejection, never partial trust.
2. **Principal & grants** — `PrincipalId` is provider-scoped
   (`provider + subject`), linkable across providers by the consumer.
   `Grant { principal, client, scopes, resources, expires }` is the unit of
   authorization; the consumer owns policy (which scopes exist, consent UI,
   admin rules). Empty scope is never a wildcard.
3. **Authentication contracts** — `Authenticator` turns provider output +
   grant state into a `Principal` for a request. Authorization decisions
   (`authorize(principal, action/resource)`) are a consumer-implemented
   trait; the crate provides scope-set algebra with fail-closed defaults
   (deny on empty/unknown scope), not community policy.
4. **Token lifecycle (OAuth AS core)** — pure protocol state machines over
   repository traits:
   - clients: registration with strict redirect_uri validation (https or
     loopback http only, exact-match at authorize/token time), client auth
     for confidential clients (secret hashed at rest, constant-time
     verification), public clients restricted to PKCE S256;
   - authorization codes: hashed at rest, single-use, short TTL, bound to
     client + redirect_uri + PKCE challenge + scope + resource;
   - access tokens: opaque (hashed at rest) by default *or* sender/resource
     -bound where required; `aud`/`resource` (RFC 8707) enforced at the
     resource server;
   - refresh tokens: rotation with family reuse detection (reuse of a
     rotated token revokes the family), revocation endpoint (RFC 7009),
     optional introspection (RFC 7662);
   - metadata: AS discovery (RFC 8414) + protected-resource metadata
     (RFC 9728); OIDC discovery/JWKS/userinfo only if/when ID-token issuance
     is in scope (phase 2).
   The AS core is storage-agnostic: `ClientRepository`, `GrantRepository`,
   `TokenRepository` traits with atomic conditional operations (single-use
   code consumption and rotation are CAS operations — they belong on
   Storage V2 primitives, see below).
5. **Sessions** — browser sessions for the AS UI are a thin cookie contract
   (httpOnly, SameSite, expiry, rotation on privilege change) layered over
   grants; API/MCP authentication stays bearer-token-only, no ambient
   cookie authority.
6. **Downstream credentials (no token passthrough)** — a
   `CredentialBroker` contract: per-principal stored credentials (write-once
   secrets, encrypted at rest by a consumer-held key — the crate defines the
   vault interface, never holds keys), fetched per operation after scope
   checks; client access tokens are never forwarded downstream. The
   OxiSport Intervals pattern is the reference behavior; the broker is
   provider-generic (key loading, redaction on egress).

### Optional adapters (features, off by default)

- `axum`: routes for discovery/authorize/token/revocation/introspection/
  protected-resource + auth middleware injecting `Principal` (no credential
  snapshots injected — downstream lookup stays behind the broker).
- `rmcp`: transport auth-info extraction for Streamable HTTP servers
  (validates bearer against the same core, including audience).
- `storage` (teloxide-storage): repositories over Storage V2 (CAS-backed
  code consumption/rotation/revocation), so AS state survives restarts and
  multiple instances without a bespoke SQL layer.

### Dependencies (use existing libraries; evaluate before adopting)

- Crypto primitives: `sha2`, `hmac`, `subtle` (constant-time compares),
  `base64`, `rand` (OsRng) — all already in the ecosystem graphs.
- OIDC client-side validation: evaluate `openidconnect` crate for discovery/
  JWKS/ID-token verification; JOSE parsing via `jsonwebtoken` or `josekit`
  only if ID tokens are issued/validated as OP (phase 2).
- OAuth AS: no mature server crate is assumed; the AS core above is
  specified as protocol state machines with conformance tests (RFC 6749/
  7636/8414/8707/9728 test vectors), borrowing types from `oauth2` only if
  evaluation shows it fits without forcing client-side assumptions.
  This evaluation is a gate before implementation, with findings recorded.

### Security invariants (acceptance-level, test-enforced)

Fail closed everywhere; least privilege (scopes per client whitelist +
consent); issuer/audience/signature/expiry/state/nonce strictly checked;
atomic issuance/consumption (CAS); secrets never logged or returned in
errors; constant-time secret comparisons; hashed codes/tokens/secrets at
rest; rate-limit hook interface (consumer-implemented limiter trait — the
crate must not ship an unthrottled AS surface without making the hook
obvious); audit events without payloads (digests and ids only).

## Phasing

- P0: core types, provider verifiers (widget, initData, bot confirmation),
  grant/session contracts, repository traits. No HTTP.
- P1: OAuth AS core + `storage` adapter (Storage V2) + conformance tests.
- P2: `axum` adapter (discovery/authorize/token/revoke + protected-resource
  metadata), `rmcp` adapter.
- P3 (optional): OIDC OP surface (ID tokens, JWKS, userinfo) and OIDC
  provider verification via `openidconnect` evaluation.

Each phase: independent security review + protocol conformance tests before
it is declared ready; Lean obligations (if any) follow the host repo's
formal-verification policy for the repo the crate lands in.
