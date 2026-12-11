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
