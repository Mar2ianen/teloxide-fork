# B8 — Small crates audit (auth, macros, moderation, renderer, statistics)

Baseline: HEAD `00e24f9368979b7c1a6fbe8ef62916ee4bb45b58`, worktree
`/home/chechulin/Projects/teloxide-audit-wt`. Audit method: full read of every
source file in scope (12,303 lines), plus targeted probes for renderer
hypotheses (executed, then removed; probes lived under `target/tmp/probe/`).

Verification run (this worktree, `TMPDIR=target/tmp`):

- `cargo test -p teloxide-auth -p teloxide-macros -p teloxide-moderation -p teloxide-renderer -p teloxide-statistics --all-features --lib`
  → **PASS**: auth 48, macros 8, moderation 23, renderer 45, statistics 36 (160 total).
- `cargo test -p teloxide-auth --lib` (no features) → 11 passed; `--features storage,oidc` → 41 passed.
- `python3 -m unittest discover -s crates/teloxide-statistics/tools` → 2 skipped (no numpy/scikit-learn in this environment).

Severity scale: **High** = exploitable/incorrect output on plausible input;
**Medium** = wrong behaviour, panic, or silent data-integrity loss on
edge-case input or host misbehaviour; **Low** = robustness, perf, diagnostics,
or contract-clarity issue.

## Scope

| Crate | Files (src) | Lines | Features / targets | Tests in-crate |
|---|---|---|---|---|
| `teloxide-auth` | 8 (`lib,error,identity,telegram,oidc,oauth,axum_adapter,rmcp_adapter`) | 5,141 | `storage`, `oidc`, `axum-adapter` (implies storage), `rmcp-adapter` (implies storage), `wasm-js` (getrandom, `wasm32-unknown` only); default = none (`Cargo.toml:19-50`) | 48 (`--all-features`), 11 (default) |
| `teloxide-macros` | 10 | 1,428 | proc-macro only, no features (`Cargo.toml:16-24`) | 8 (rename rules only) |
| `teloxide-moderation` | 1 (`lib.rs`) | 2,199 | none; edition 2021, `rust-version = "1.94"` pinned locally (`Cargo.toml:4-5`), no teloxide/sqlx deps | 23 |
| `teloxide-renderer` | 13 | 1,787 | none (`Cargo.toml:15-22`); depends only on `teloxide-core` (default-features off) | 45 |
| `teloxide-statistics` | 6 + 2 Python tools | 1,748 | default = `render`; `sentiment`, `engagement`, `reputation` (anyhow+serde_json), `storage` (implies engagement+serde_json) (`Cargo.toml:13-21`) | 36 (all-features) + 2 Python (skipped here) |

Out of scope (not read except where a contract references them): `teloxide`
facade re-exports, `teloxide-core` types, `teloxide-storage` V2 internals,
downstream host adapters for moderation, and downstream compile tests for the
macro (assumed to live in the `teloxide` crate — see Open questions).

No `unsafe` in any of the five crates (grep-verified). TODO/FIXME inventory:
macros `attr.rs:26` (syn-2 parser rewrite), `command.rs:99` (remove `description = "off"`),
`Cargo.toml:13` (missing README); renderer `render.rs:93` (clone FIXME),
`tag.rs:60` (HACK comment); none in auth/moderation/statistics.

## Architecture

### teloxide-auth

Layered: identity providers mint `AuthenticatedIdentity` → `Principal`;
transport-independent OAuth2 AS core over `teloxide-storage` V2 CAS;
axum/rmcp adapters on top. Secret material is never stored plaintext:
codes/tokens/secrets are SHA-256 lookup keys (`oauth.rs:622,899,984,1109`),
client secrets stored as `secret_hash` (`oauth.rs:551-553`), authorization
codes minted at poll time for the bot flow (`oauth.rs:806-818`).

```mermaid
flowchart TD
  TW[Telegram widget<br/>telegram.rs] --> ID[AuthenticatedIdentity<br/>identity.rs]
  TM[MiniApp initData<br/>telegram.rs] --> ID
  OI[OIDC id_token RS256<br/>oidc.rs] --> ID
  ID --> OA[OAuthServer core<br/>oauth.rs · feature storage]
  OA --> ST[(teloxide-storage V2<br/>client/code/tok/fam/confirm keys)]
  OA --> AX[axum_adapter: routes + authenticate_bearer]
  OA --> RM[rmcp_adapter: tower BearerAuthLayer]
  AX --> RMCP[RMCP service]
```

Key flows: `authorize` (exact redirect match + PKCE S256 + scope subset,
`oauth.rs:579-641`) → `exchange_code` (CAS consume, failed-PKCE counter ≤3,
`oauth.rs:889-967`) → `mint_token_pair_with_hashes` (family append then token
inserts, `oauth.rs:1083-1189`) → `refresh` (CAS rotation with precomputed
successor hash, grace window, reuse→family revoke, `oauth.rs:979-1065`) →
`validate_access` (kind/revoked/expiry + family + audience + scope,
`oauth.rs:1239-1288`). Bot flow: `begin_bot_authorization` writes 3 records
(pending/confirm/lookup, `oauth.rs:669-705`), `confirm_bot_authorization`
counts bad codes (lock at 5, `oauth.rs:719-764`), first poll mints the code
take-once (`oauth.rs:773-822`).

### teloxide-macros

Single derive `BotCommands` (`lib.rs:20-25`). Pipeline:
`CommandEnum::from_attributes` (enum-level defaults) → per-variant
`Command::new` (rename/prefix/parser merge) → `impl_parse_args` (Default =
single `FromStr`, Split = separator split, Custom = user path) →
three generated methods (`descriptions`, `parse`, `bot_commands`).

```mermaid
flowchart LR
  IN[DeriveInput] --> CE[CommandEnum attrs<br/>command_enum.rs]
  IN --> CV[Command per variant<br/>command.rs]
  CE --> CV
  CV --> PI[impl_parse_args<br/>fields_parse.rs]
  CV --> PD[impl_parse match<br/>bot_commands.rs:170-223]
  CV --> DS[descriptions / bot_commands]
  PI --> PD
```

Attribute grammar is parsed by a syn-1-era hand parser (`attr.rs:11-54`,
TODO at `attr.rs:26-34`) into `Attr { key-path, value }` pairs, then folded
into `CommandAttrs` with duplicate detection (`command_attr.rs:64-141`).
Generated identifiers are hygiene-hardened: `local_names` collects every
ident in the input and mints `__teloxide_<role>` names (splitting with
trailing `_` on collision) at mixed-site spans (`bot_commands.rs:35-57`).
Crate path resolution goes through `proc-macro-crate` with `::teloxide`
fallback (`bot_commands.rs:20-30`).

### teloxide-moderation

Single-file sanction executor over injected ports. No detector/policy, no
Telegram wire types, no SQL: the host supplies `ModerationStore` /
`RevokeStore` / `WarnStore` / `UndoStore` (durable intents) and
`TelegramEffectPort` (effects, the only place transport errors are
classified into `Applied/Rejected/Unknown`).

```mermaid
sequenceDiagram
  participant X as Executor
  participant S as ModerationStore (host)
  participant T as TelegramEffectPort (host)
  X->>S: prepare_batch (all intents, one txn)
  loop per target
    X->>S: start_prepared
    X->>T: apply_mute / apply_ban
    X->>S: mark_succeeded / mark_failed
  end
```

Four entry points: `execute_restriction_batch` (`lib.rs:886-1008`),
`execute_revoke_batch` (`767-844`), `execute_undo_claimed` (`685-747`),
`execute_warn_batch` (`607-632`), plus the pure decision table
`decide_undo_claim` (`519-563`). DB-string enums (`SanctionKind`,
`ActionStatus`, `OperationKind` incl. historical `Legacy`, `BatchStatus`,
`AuditEventKind`) pin stored wire strings (`140-334`).

### teloxide-renderer

Three layers: (1) string builders `html.rs` / `markdown.rs` (bold/link/code
helpers, `escape`, `escape_link_url`); (2) render IR `render.rs`: entities →
`Tag` stream (start/mid-newline/end at UTF-16 offsets, sorted by
`cmp_position`) → single pass over `encode_utf16()` emitting tags via a
`TagWriter` function table (`render/tag.rs:134-201`, `render/html.rs`,
`render/markdown.rs`); (3) `Renderer::new` + `as_html`/`as_markdown` plus the
`RenderMessageTextHelper` trait for `Message` (`render/helper.rs:40-60`).
Unhandled entity kinds are kept as visible text and reported via
`passthrough_entities()` (`render.rs:118-132`). Literal escaping policy is
centralised in `render/literal_policy.rs` (MarkdownV2 reserved set, HTML
`&<>`); attribute escaping in `render/html.rs:97-107`.

```mermaid
flowchart LR
  E[MessageEntity list] --> N[Renderer::new<br/>tags + passthrough]
  N --> S[sort_unstable_by cmp_position]
  S --> F[format: UTF-16 walk + TagWriter]
  F --> H[as_html]
  F --> M[as_markdown]
  B[html.rs / markdown.rs builders] -.independent.-> F
```

### teloxide-statistics

Pure computation by default (`sentiment`, `engagement`, `format`,
`reputation`), opt-in CAS persistence (`storage`) over teloxide-storage V2.
Storage layout (documented `storage.rs:15-28`): `msg:{id}` dedup records,
`author:{id}` projections (sorted days + messages + applied-source set),
`authors-index` (single Vec maintained by CAS), `rx-ev:{id}`, `rx-day:{day}`,
`rx-snap:{len}:{msg}:{emoji}`, `meta` (schema version 1 + day-boundary
fingerprint, fail-closed on mismatch `storage.rs:240-276`). Exactly-once
convergence is by replay healing: dedup insert precedes projection CAS, and
the applied-source set lives in the same CAS as the counts (`storage.rs:30-44`).

```mermaid
flowchart TD
  ME[MessageEvent] --> D1[msg: dedup]
  D1 --> P[author: CAS projection]
  P --> IX[authors-index CAS]
  RA[ReactionAddition] --> D2[rx-ev: dedup]
  D2 --> RD[rx-day: aggregates CAS]
  RS[ReactionSnapshot] --> SN[rx-snap: latest-wins]
  P --> CR[cumulative_returns]
  RD --> RW[reaction_additions_in_window]
```

## Contracts & invariants

### teloxide-auth

- Fail-closed everywhere: empty bot token rejected before any HMAC
  (`telegram.rs:51-59`), duplicate `initData` keys rejected (`164-173`),
  saturating freshness arithmetic (`40-49`), empty scope grants nothing
  (`identity.rs:87-92`), missing family record = invalid grant
  (`oauth.rs:1003-1008,1259-1264`).
- Hand-written `Debug` redacts secrets on all DTOs, verifiers, and the
  `Ready { code }` variant (`oauth.rs:119-130,150-159,239-301,1366-1430`;
  `telegram.rs:230-275`; `oidc.rs:95-104`) — test-pinned
  (`oauth.rs:1934-2000`).
- Single-use codes via CAS `used=true`; failed PKCE attempts counted, code
  dies at 3 (`oauth.rs:911-929`); scopes/grants re-validated against the
  current client record at exchange and refresh (`930-932,1002`).
- Refresh reuse outside grace revokes the whole family; inside grace =
  plain `invalid_grant` (`oauth.rs:1009-1025`). Absolute family TTL caps
  sliding renewal (`1107-1134`). Rotation revokes superseded access tokens
  best-effort (`1039-1040`).
- Audience binding is mandatory-shaped: `validate_access(None)` accepts
  only tokens issued unbound; `Some("")` rejected for both resource and
  scope (`oauth.rs:1246-1272`).
- Revocation is oracle-free: unknown token / wrong client / bad auth all
  return `Ok(())` (`oauth.rs:1195-1225`).
- OIDC is pinned: RS256 only, exact issuer, audience contains client_id,
  `exp/nbf/iat` vs caller clock + leeway ≤3600, signature verified before
  claims are trusted (`oidc.rs:191-271`). JWKS: 1..=32 RSA keys, no
  duplicate `kid`, size-capped modulus/exponent after zero-trim (`134-179`).
- Consumer obligations (documented, unenforced): rate limiting, consent +
  CSRF before `/authorize`, out-of-band confirmer verification, pruning
  (README:47-66; `axum_adapter.rs:25-45`). No pruning exists in the core.

### teloxide-macros

- Grammar: `#[command(prefix, description, rename, rename_rule, parse_with,
  separator, command_separator, hide, hide_aliases, alias, aliases)]` +
  literal doc comments as descriptions (non-literal `#[doc = include_str!(..)]`
  silently ignored, `command_attr.rs:68-73`).
- Precedence: variant `rename` > variant `rename_rule` > enum `rename_rule`
  (default `identity`, `command.rs:56-66`); variant prefix/parser override
  enum (`command.rs:68-71`); `separator` only valid with
  `parse_with = "split"` (`command_attr.rs:226-248`).
- Enum-level `rename/hide/hide_aliases/aliases` and variant-level
  `command_separator` are compile errors (`command_enum.rs:49`,
  `command.rs:49-54`). `rename` + `rename_rule` on one variant is an error
  (`command.rs:58-63`).
- Generated `parse`: split on `command_separator`, `@botname` suffix must
  match case-insensitively else `WrongBotName`; exact match on prefixed
  name first, then per-variant alias guards (`bot_commands.rs:189-223`).
  `bot_commands()` registration strips the prefix (`command_name.rs:6-8`)
  while `descriptions()` shows the prefixed name (`bot_commands.rs:140`).
- `description = "off"` (non-doc) disables help listing and emits a
  deprecation warning via a spanned `#[deprecated]` const
  (`command.rs:98-108`, `bot_commands.rs:143-151`); `hide` hides from both
  listings but stays parseable.

### teloxide-moderation

- Prepare-all → start → effect → finish, strictly sequential per target in
  all four executors. Non-`pending` prepared statuses never reach Telegram
  (`lib.rs:940-961,797-816`); `start_* == false` ⇒ `AlreadyRunning`, effect
  not attempted.
- Restriction path validates before any port call: slice alignment, action
  == `kind.as_str()`, single batch+chat (`897-927`). Misaligned store
  responses abort before any start (`928-931`).
- `decide_undo_claim` branch order is pinned legacy semantics:
  expired → already-undone → status gate → warn restore/revoke →
  existing-op reuse → inflight → revoked-restore gate → latest-active
  (`513-563`), exhaustively tested (`2024-2131`, 14,400 combinations).
- Wire pin: `BatchTarget` serde format exact (`1439-1456`);
  `requested_username()` only for `Username` source (`124-130`).
- Defaults in `TelegramEffectPort` for clear/restore/reapply are
  `Rejected` (fail-safe unsupported, `411-436`).

### teloxide-renderer

- Entities are UTF-16 offset/length; boundaries at surrogate pairs are
  handled by deferring the decoded char (`render.rs:154-182`, replacement
  char fallback instead of panic).
- Tag ordering: by offset, then `End < MidNewLine < Start`
  (`render/tag.rs:58-66`), starts at a shared edge ordered by descending
  length (outer first), ends by ascending offset (`render/tag_order.rs:5-27`).
- HTML text escapes `&<>` only (quotes legal in text, `html.rs:117-139`);
  renderer attributes additionally escape `"` (`render/html.rs:97-107`).
  MarkdownV2 text escapes the full reserved set (`literal_policy.rs:3-25`).
- Standalone `markdown::escape_code` escapes only `` ` `` and `\`
  (`markdown.rs:187-195`); `escape_link_url` escapes `` ` ``, `)`, `\`
  (`markdown/link_destination_policy.rs:2-4`) with a round-trip decode test
  over a 2-char alphabet (`markdown.rs:343-370`).
- Lossy kinds (Mention, Hashtag, Url, …) pass through as text and are
  reported, never silently dropped (`render.rs:87-91,118-132`).

### teloxide-statistics

- Sentiment: unlisted/empty/custom emoji ⇒ `Unknown`, never forced
  (`sentiment.rs:59-75`); activity counts are exact-match after stripping
  U+FE0F only.
- `None` ≠ zero: rates with empty denominators, immature cohorts, and
  non-positive horizons are `None` (missing), distinct from a valid `0.0`
  (`engagement.rs:10-23,129-177`).
- Reputation: `score = sigmoid(dot + intercept)`, `None` on length mismatch
  or non-finite inputs; calibration bands fail-closed to score 0 on invalid
  config (`reputation.rs:94-110,152-158`); scores are supporting evidence
  only (module docs + `docs/REPUTATION_MODEL_CARD.md:50-52`).
- Storage: conflicting replay (same source id, different payload) is a
  typed `ConflictingDuplicate`, never a silent `Duplicate`
  (`storage.rs:348-366,411-440`); dangling author index fails closed
  (`541-543`); snapshots are arrival-order independent at equal timestamps
  (strictly greater count wins, `463-468`).

## Defects

### teloxide-auth

- **B8-D01 (Medium)** OIDC inputs are unbounded before allocation: JWKS JSON
  is fully parsed, then each `n`/`e` is base64-decoded in full before the
  size cap applies after zero-trimming (`oidc.rs:132-159,162-168`; the test
  itself pads 3,000 leading zero bytes, `oidc.rs:478-492`). `verify_id_token`
  applies no length cap to the token or any segment before decoding
  (`oidc.rs:191-222`) — unlike `initData`, which caps at 8 KiB
  (`telegram.rs:158-160`). A hostile token/JWKS source can force large
  allocations. *Fix:* cap token length, JWKS document bytes, and decoded
  `n`/`e` segment lengths before materialising.
- **B8-D02 (Low)** OIDC RSA parameters have a maximum but no explicit
  minimum modulus size or exponent sanity check in this crate; anything
  `rsa::PublicKey::new` accepts passes (`oidc.rs:162-175`). Mitigated by
  JWKS being a trusted consumer-supplied document, but a compromised or
  misconfigured JWKS could pin a trivially factorable key. *Fix:* enforce
  a minimum modulus bit length and odd exponent ≥ 3 in the loader.
- **B8-D03 (Low)** `IdentityProvider::verify` for OIDC silently passes
  `expected_nonce = None` (`oidc.rs:274-283`). A consumer using the trait
  in a nonce-issuing flow loses replay binding without any error — the
  comment documents it, but the trait contract invites the mistake.
  *Fix:* document loudly at the trait, or require nonce via a separate
  trait; consider returning an error when a nonce was issued (API design).
- **B8-D04 (Low)** `random_token(0)` returns an empty string and the helper
  draws one `rand::random::<u8>()` per byte into a `Vec` (`identity.rs:105-109`);
  `sha256_hex` formats one `String` per byte (`identity.rs:112-116`).
  Internal callers pass 16/32, so impact is a footgun for public reuse plus
  needless RNG calls/allocations on every token operation. *Fix:*
  `fill_bytes` into a boxed slice, `debug_assert!(num_bytes > 0)`, reuse a
  single capacity-64 buffer for hex.
- **B8-D05 (Medium)** Token-family `token_hashes` grows append-only forever
  (2 entries per rotation, `oauth.rs:1147-1150`), and every rotation calls
  `revoke_family_access_tokens` over the *entire* history
  (`oauth.rs:1040,1067-1081`) — O(n) per rotation, O(n²) over a family's
  90-day default life, plus an ever-growing JSON record. The same record is
  cloned on every CAS retry (`oauth.rs:836`). *Fix:* track only live
  access-token hashes (or the latest access hash) for rotation revocation;
  prune on rotation.
- **B8-D06 (Medium)** Revocation side-effects swallow errors: rotation's
  access-token revocation and `revoke_family`'s per-token CAS use
  `let _ =` / `continue` (`oauth.rs:846-858,1067-1081`). If those CAS loops
  exhaust retries, the superseded access token stays valid until expiry
  (family is *not* revoked on the rotation path), contradicting the
  documented "rotation kills the superseded access token" (`oauth.rs:976-978`).
  *Fix:* propagate or metric/log-and-reconcile; add a failing-backend test.
- **B8-D07 (Low)** `bot_authorization_result` mints the authorization code
  *before* the take-once CAS (`oauth.rs:806-818`): every losing concurrent
  poll (and every CAS retry) inserts an orphan `CodeRecord` whose plaintext
  is discarded. Fail-closed but storage-bloating under poll bursts.
  *Fix:* claim first with a pre-generated code hash, then insert the record
  once (requires storing the hash, not the code, pre-claim).
- **B8-D08 (Low)** `begin_bot_authorization` writes three records
  non-atomically (`oauth.rs:676-705`); a crash between inserts leaves a
  `confirm-pending` record whose poll returns `Pending` forever — the poll
  checks expiry only on the confirm record (`oauth.rs:778-799`), and
  `PendingAuthorize` stores no expiry (`1321-1325`). Cleanup on handled
  errors is best-effort only. *Fix:* store expiry in the pending record and
  return `Expired` for lookup-less pendings past it.
- **B8-D09 (Low)** `mint_token_pair_with_hashes` appends hashes to the
  family record before inserting token records (`oauth.rs:1135-1180`); a
  storage failure/crash in between leaves dangling hashes in the family
  forever (same class as B8-D05 growth), and a refresh-record insert
  collision after the access insert leaves a half-pair. Validation stays
  fail-closed. *Fix:* insert tokens first, then family-append with the
  existing re-check, accepting the inverse orphan window, or add cleanup.
- **B8-D10 (Low)** Axum `/authorize` has an "unreachable" fallback that
  concatenates `code`/`state` into the redirect URI *unencoded*
  (`axum_adapter.rs:313-322`). Reachability depends on core invariants
  holding forever; if reached, a hostile `state` injects parameters
  (the exact bug the main path's comment at `301-304` prevents).
  *Fix:* return 500 in the fallback instead of building the URL.
- **B8-D11 (Low)** `OAuthConfig::validate` checks only non-empty issuer,
  positive TTLs, grace ≤3600, non-empty scopes (`oauth.rs:68-91`): issuer
  need not be absolute/parseable (discovery then emits malformed endpoint
  URLs, `oauth.rs:1298-1301`), and `supported_scopes` entries are not
  validated as scope tokens (duplicates, embedded whitespace pass).
  *Fix:* parse issuer as an absolute URL/URI; validate each scope token.
- **B8-D12 (Low)** Error-text contract drift: module doc promises messages
  "never embed stored records" (`error.rs:3-4`), but
  `OAuthError::Storage`'s `Display` embeds the backend error
  (`error.rs:77-78`). The axum adapter sanitises to `server_error`
  (`axum_adapter.rs:80-91`); core-only consumers logging `Display` leak
  backend detail. *Fix:* align doc or sanitise at the core.
- **B8-D13 (Info)** Bearer-header parsing is duplicated verbatim in
  `axum_adapter.rs:145-159` and `rmcp_adapter.rs:157-168` (drift risk, e.g.
  the rmcp copy adds `ToOwned`); token endpoint supports only
  `client_secret_post`/public clients as discovery advertises
  (`axum_adapter.rs:350-396`, `oauth.rs:1292-1295`) — RFC 6749 `Basic`
  client auth is an interop gap to confirm as intended. PKCE challenge
  charset rejects `.`/`~` that RFC 7636 allows in challenges
  (`oauth.rs:368-375` vs verifier `378-382`): harmless for SHA-256
  base64url challenges, stricter than spec.

### teloxide-macros

- **B8-D14 (Medium)** No validation of the *final* command namespace:
  duplicate names after rename rules, alias == name/other command's name,
  alias-vs-alias collisions, empty `rename`, and names containing spaces,
  `@`, or the command separator all pass the macro silently
  (`command.rs:56-66`, `command_name.rs:6-8`). Duplicates become literal
  duplicate match arms (`bot_commands.rs:211-219` → unreachable-pattern
  warnings or silent first-wins for alias guards). *Fix:* collect final
  prefixed names + aliases into a map in `bot_commands_impl` and
  `compile_error_at` collisions with spans (alias spans are already stored,
  `command.rs:20`).
- **B8-D15 (Medium)** `prefix`, `separator`, and `command_separator` are
  unchecked strings (`command_enum.rs:55-63`, `command.rs:68-71`):
  empty/multichar `command_separator` changes `splitn(2, …)` semantics
  (`bot_commands.rs:196`), a prefix containing `@` breaks the
  `@botname` split (`bot_commands.rs:199-208`), and empty `separator`
  makes the split parser tokenise per character (`fields_parse.rs:188`).
  *Fix:* reject empty `command_separator`, `@`/newline in prefix/separator.
- **B8-D16 (Low)** Diagnostic quality: the unexpected-attribute error omits
  valid keys `rename_rule`, `command_separator`, `hide_aliases`
  (`command_attr.rs:200-206`); "duplicate attribute" names no attribute
  (`command_attr.rs:97`); duplicate `description =` silently joins with
  `\n` instead of erroring like every other key (`command_attr.rs:101-127`);
  the Default-parser arity error is a generated `::std::compile_error!` at
  call-site span (`fields_parse.rs:136-138`), pointing nowhere useful.
  *Fix:* span-aware errors carrying the existing `Span` slots.
- **B8-D17 (Low)** `teloxide_crate_path` maps *any* `proc-macro-crate`
  error to `::teloxide` (`bot_commands.rs:20-30`): a renamed-dependency
  detection failure degrades into unresolved-path errors at every generated
  use instead of one actionable macro error. *Fix:* distinguish
  `CrateNotFound` → `compile_error!("teloxide crate not found …")`.
- **B8-D18 (Low)** Generated `parse` always allocates: `args` is
  `.to_owned()` before matching (`bot_commands.rs:210`) and every parser
  signature takes an owned `String` (`fields_parse.rs:126,150,187`), so
  even unit variants and unknown commands pay an allocation per message.
  *Fix (API-breaking tradeoff):* borrow `&str` through parsers, or defer
  arg materialisation into the matched arm.
- **B8-D19 (Info)** Maintenance debt: syn-1-era attribute parser with an
  explicit TODO (`attr.rs:26-34`), a commented-out `expect_path`
  (`attr.rs:208-214`), and joke diagnostics (`:shrug:`/`:mag:`,
  `attr.rs:233-234`). The recursive `Attrs`/`AttrValue` parsers
  (`attr.rs:120-161,257-273`) recurse on nesting depth — compile-time only,
  self-inflicted input.

### teloxide-moderation

- **B8-D20 (Medium)** `TargetRef`'s invariants are unenforced: variants are
  `pub`, so `TargetRef::User(-5)` constructs directly, bypassing
  `user()`/`sender_chat()` validation (`lib.rs:40-60`) — and no executor
  takes a `TargetRef` at all; all ports and entry points use raw `i64`
  (`lib.rs:396-436,607-632,767-844,886-1008`). Invalid ids (0/negative
  users) flow straight to Telegram. *Fix:* make variants crate-private with
  constructors as the only entry, or accept `TargetRef` in executors.
- **B8-D21 (Medium)** Duplicate target ids in one batch are never rejected
  by any executor. Prepared slots are a snapshot taken before any effect
  (`lib.rs:928,933-1006`), so two slots for the same user can both be
  `pending` with distinct action ids and the Telegram effect fires twice
  unless the host store dedupes within its prepare transaction — a
  requirement the port contracts do not state (`lib.rs:373-379`).
  *Fix:* reject duplicates in-crate, or document the host obligation.
- **B8-D22 (Medium)** Error-propagation asymmetry loses partial results:
  revoke/undo `finish_*` errors abort the whole batch with `Err`
  (`lib.rs:827-836,714-723`), discarding outcomes for already-processed
  targets; the restriction executor instead continues per-target and
  returns `AppliedUnrecorded` (`lib.rs:971-1005`). Same for
  `previous_action`/`start_*` errors mid-batch in undo/revoke.
  *Fix:* unify semantics — either an outcome-carrying error or
  continue-and-collect-first-error.
- **B8-D23 (Medium)** Cancellation window with no recovery contract:
  between `start_*` (row → Processing) and `finish_*`, a dropped executor
  future (timeout, shutdown) strands the row in Processing; redelivery then
  yields `Uncertain` forever (`lib.rs:962-970`). Even without cancellation,
  a failing `mark_failed` is only logged (`lib.rs:985-998`) leaving the
  same stuck state. The crate documents no lease/sweeper obligation for
  hosts. *Fix:* document required Processing-row reconciliation in the port
  contract, or carry a start timestamp/lease.
- **B8-D24 (Low)** Store-returned data is trusted beyond the validated
  preparation: the Telegram effect and outcome use
  `PreparedAction.expires_at` without comparing it to
  `Preparation.expires_at` (`lib.rs:938-970`); revoke never checks
  `prepared.action == preparation.expected_action` (`lib.rs:792-842`);
  undo never validates `ClaimedUndo.action`. A buggy host store silently
  applies different durations/actions. *Fix:* cross-check and map mismatch
  to `Error::Store`.
- **B8-D25 (Low)** `BatchTarget` has constructors without validation and
  `pub` fields + `Deserialize`: `user_id <= 0`, `Username` source with
  `requested_username: None` (→ silently `None` from the accessor), or
  `reply()` with `Some(username)` all construct fine (`lib.rs:95-135`).
  `requested_username()` is documented as "normalized" but nothing
  normalises (`lib.rs:124-130`). *Fix:* validating constructors (empty/whitespace
  username rejected) and `#[serde(try_from)]`-style checks.
- **B8-D26 (Low)** Error taxonomy inconsistency: wrong slot count from
  `prepare_batch` is `Error::Store` (`lib.rs:929-931`) while the identical
  misalignment in warn/revoke is `Error::InvalidInput`
  (`lib.rs:619-621,788-790`); `Error` has no `source()` chaining
  (`lib.rs:20-35`). Also empty batches are not short-circuited (they reach
  `prepare_batch` with alignment vacuously true, `lib.rs:897-928`), and
  mixed `actor_user_id` within a batch is unchecked (only batch+chat are,
  `lib.rs:919-927`).
- **B8-D27 (Info)** `TargetRef::SenderChat` and its accessors are dead
  surface for this crate — module doc puts sender-chat ops out of scope
  (`lib.rs:5-7`) and every executor is user-only (see Open questions).
  `decide_undo_claim` also accepts internally inconsistent snapshots
  (present op with `kind/status = None`; Pending + `kind = None` ⇒
  `RestrictionClaimed`, `lib.rs:538-548`) — fail-closed enough given host
  trust, but the snapshot invariants are nowhere stated.

### teloxide-renderer

- **B8-D28 (High)** `html::link` does not escape `"` in the URL: `escape()`
  handles only `&<>` (`html.rs:123-139`) and `link` interpolates the result
  into a quoted attribute (`html.rs:72-74`). Probe:
  `link("https://e.com/\"><script>…", "x")` →
  `<a href="https://e.com/"&gt;&lt;script&gt;…">x</a>` — the attribute is
  terminated early (attribute injection; `code_block_with_lang` already
  replaces `"` at `html.rs:100`, and the render-IR path escapes attributes
  properly at `render/html.rs:97-107`). *Fix:* escape `"` (and reject
  whitespace/control/scheme confusion) in `link`, sharing `write_attribute`.
- **B8-D29 (Medium)** `markdown::link` inserts the label verbatim
  (`markdown.rs:84-96`): a label containing `](` breaks out and forges a
  link destination. Probe: label `x](https://evil.example/) [y` →
  `[x](https://evil.example/) [y](https://e.com/)`. The HTML twin escapes
  text (`html.rs:73`) and `user_mention_or_link` escapes before calling
  (`markdown.rs:202`), so the safe convention exists but `link`/`user_mention`
  (`markdown.rs:101-103`) don't follow it; the doc only promises URL
  escaping. *Fix:* escape reserved chars in the label (breaking) or rename
 /document as raw-markup API with a pinned test.
- **B8-D30 (Medium)** `Renderer` panics on hostile entity values (probe-verified):
  `TextMention` with `UserId(0)` panics in `get_extra_size_for_tags`
  (`render/tag.rs:187`, `ilog10(0)`); `offset + length` overflows
  (`render.rs:110`, debug panic, release wrap to a bogus end tag); the
  capacity `sum()` and `text.len() + extra` are unchecked
  (`render/tag.rs:154-201`, `render.rs:147-148`). Entities arrive from
  deserialized updates, so these are remotely triggerable inputs in
  principle. *Fix:* filter/clamp invalid ranges in `Renderer::new`,
  `saturating_add` everywhere, `ilog10` guard for 0.
- **B8-D31 (Medium)** Zero-length and out-of-range entities render garbage
  (probe-verified): a zero-length `Bold` emits `</b><b>` (End sorts before
  Start at the same offset, `render/tag.rs:58-66` + `render.rs:113`), and an
  entity past end-of-text emits fabricated trailing tags (`abc<b></b>`,
  flush loop `render.rs:184-186`). *Fix:* drop or clamp zero-length and
  out-of-text ranges at construction; add tests.
- **B8-D32 (Medium)** Markdown code/pre content is over-escaped:
  `format()` applies the plain-text writer to every char with no entity
  context (`render.rs:154-182`, writer `render/markdown.rs:24`), so Code/Pre
  spans escape `.`/`_`/`*` etc. Probe: code `` a.b_c*d\e`f `` renders as
  `` `a\.b\_c\*d\\e\`f` `` — bytes differ from the crate's own
  `escape_code` contract (`markdown.rs:187-195`, only `` ` `` and `\`).
  Telegram code spans treat backslash literally outside those two escapes,
  so round-tripped code is corrupted. *Fix:* track Code/Pre context in the
  IR walk and switch the char writer inside those spans.
- **B8-D33 (Low)** Markdown link-destination policies diverge: standalone
  `escape_link_url` escapes `` ` ``, `)`, `\`
  (`markdown/link_destination_policy.rs:2-4`) while the render IR escapes
  only `)` and `\` (`render/markdown.rs:101-108`); neither escapes space,
  newline, controls, or `(` — probe: `link("https://e.com/a b\nc", "t")`
  emits the raw space/newline inside `(…)`. Relatedly,
  `markdown::code_block_with_lang` escapes the language with the general
  text escaper, so a newline in `lang` splits the fence header (probe:
  `` ```a\nb\`c ``), while the render-IR path strips CR/LF
  (`render/markdown.rs:110-120`). *Fix:* one shared destination/language
  policy; reject or escape control/space characters.
- **B8-D34 (Medium)** Render-IR markdown interpolates two payloads into
  `tg://` destinations without destination escaping, probe-verified:
  `CustomEmoji` id is written verbatim (`render/markdown.rs:79-83`) — id
  `1) https://evil.example/ (` closes the destination early; `DateTime`
  format is escaped only for `\`/`)` (`render/markdown.rs:91-94`) so
  `&unix=9` in the format forges a duplicate query parameter. The HTML path
  escapes both as attributes. *Fix:* run ids/formats through the (unified,
  B8-D33) destination escaper and validate the emoji-id charset.
- **B8-D35 (Low)** Perf/allocation nits in the IR: `Renderer::new` rescans
  the UTF-16 stream per blockquote entity (`render.rs:98-108`) on top of
  the full scan in `format()`; `get_extra_size_for_tags` allocates a
  `String` per `DateTime` tag (`render/tag.rs:197`) and underestimates
  escaped expansions (harmless reallocation); `Kind::clone()` per tag
  (`render.rs:93-95`, cheap for str-ref kinds but the FIXME stands);
  `markdown::link`/`escape_link_url` `expect()` on length overflow
  (`markdown.rs:88,167`, practically unreachable). The many `unreachable!()`
  for `MidNewLine` (`render/tag.rs:102,176-193`; both writers) are safe only
  by the construction invariant that mid-tags exist solely for blockquotes
  (`render.rs:97-108`) — fragile for future Kind additions.

### teloxide-statistics

- **B8-D36 (Medium)** Reputation loader does not enforce the documented
  feature contract: module doc says "unknown feature names are rejected at
  load time" (`reputation.rs:3-6`), but `load` accepts *any* non-empty
  names, duplicates included, and any version string (`reputation.rs:124-148`;
  the unit test loads features `["a","b"]`, `reputation.rs:170-175`).
  `FEATURES_V1`/`FEATURES_V2` (`reputation.rs:16-43`) are never consulted.
  A misordered/duplicated artifact silently produces wrong scores.
  *Fix:* validate against V1/V2 sets (exact names, no duplicates, order per
  artifact declaration), or correct the doc and pin the weaker contract.
- **B8-D37 (Low)** `ReputationModel`/`Calibration` fields are `pub`
  (`reputation.rs:47-65`), so post-load mutation can inject NaN weights;
  `score` checks only input finiteness, so dot-product overflow to
  ±∞/NaN saturates the sigmoid to a spurious 0.0/1.0 (or NaN)
  (`reputation.rs:152-158`). *Fix:* private fields + validated constructors,
  or re-validate in `score`.
- **B8-D38 (Low)** Engagement inputs are unvalidated: `engagement_rate` /
  `reply_share` return ratios > 1.0 when numerator > denominator
  (`engagement.rs:10-23`); `segment_user` accepts impossible triples
  (e.g. `messages > 0` with `active_days = 0`, `New` beating `Regular`
  regardless of `active_days`, `engagement.rs:39-50`). *Fix:* document as
  caller-trusted or return `None` on invariant violation.
- **B8-D39 (Low)** `retention_table` allocates one row Vec per cohort of
  length `max_offset + 1` with no bound (`engagement.rs:55-86`): a huge
  `max_offset` hangs/OOMs; a negative one silently yields empty rows.
  `cumulative_returns` rescans all users×days per horizon
  (`engagement.rs:139-177`). *Fix:* bound `max_offset`, sort horizons and
  sweep users once.
- **B8-D40 (Low)** Overflow panics (debug) / wraps (release) on extreme
  counts: `SentimentCounts::total`/`positivity` plain `+`
  (`sentiment.rs:39-51`) and window summation `+=`
  (`storage.rs:570`, reachable: per-day counts saturate at `u64::MAX`,
  `storage.rs:433-434`, then sum across days). Realistically needs corrupt
  or adversarial stored data. *Fix:* `saturating_add` (storage writers
  already saturate).
- **B8-D41 (Low)** Sentiment matching is exact-string after stripping only
  U+FE0F (`sentiment.rs:54-75`): skin-tone variants (`👍🏽`), ZWJ forms not
  in the tables, and whitespace-padded emoji all classify `Unknown`,
  silently skewing aggregates; `classify` also allocates a skeleton
  `String` and linearly scans ~73 table entries per call
  (`sentiment.rs:62-74,77-144`). *Fix:* strip modifiers/trim (or document
  exact-match), hoist to a static map.
- **B8-D42 (Medium)** Storage scalability hotspots (partially documented at
  `storage.rs:35-39`): `authors-index` is one CAS-maintained `Vec` —
  linear `contains` + full re-encode per new author, O(N²) total, single
  contention point (`storage.rs:322-333`); per-author/per-day
  applied-source sets re-encode whole history per ingest
  (`storage.rs:368-393,425-437`); `cumulative_returns` does one sequential
  backend `get` per author then rebuilds the full activity vec
  (`storage.rs:536-549`); `reaction_additions_in_window` is one sequential
  `get` per day over an unbounded caller window (`storage.rs:555-575`).
  *Fix:* sharded index keys / prefix scan when V2 grows one; bounded
  windows enforced in-crate.
- **B8-D43 (Low)** Storage API taxonomy: empty ids return
  `StorageError::InvalidKey` wrapped as `StatsError::Storage`
  (`storage.rs:341-343,404-406,449-451`; test-pinned at `storage.rs:871`),
  conflating caller error with backend error; `DayBoundary` ranges are
  unvalidated (`storage.rs:61-71`); `format::first_text_chars` truncates by
  `char` count, splitting grapheme clusters (`format.rs:21-30`);
  `message_link` formats negative ids into broken `t.me/c/-…` URLs with no
  guard (`format.rs:10-17`, doc says caller passes bare id). The Python
  trainer docstring says "nine FEATURES_V2 names" over a 12-name list
  (`tools/train_reputation.py:5,23-36`).

## Test coverage

Method: in-crate unit tests only (no external harness in scope). All suites
pass at HEAD (see Verification run). Counts: auth 48 all-features / 11
default, macros 8, moderation 23, renderer 45, statistics 36 Rust + 2 Python
(skipped without numpy/scikit-learn — verified `skipped=2` in this env).

**teloxide-auth** — Strong protocol coverage: widget/initData happy path,
tamper, wrong token, stale/future extremes, duplicate-secret Debug redaction
(`telegram.rs:295-430`); OIDC valid/array-aud/nonce/tamper/alg-confusion/
issuer/audience/expiry/leeway/JWKS shape+padding (`oidc.rs:286-515`);
OAuth full flow, rotation+reuse+grace, expiry caps, bot lockout, revocation
oracle-silence, registration bounds, PKCE rejection, config boundaries,
Debug redaction (`oauth.rs:1470-2616`); axum full HTTP flow, state-injection
redirect, 401 without identity, bot roundtrip (`axum_adapter.rs:492-879`);
rmcp gate incl. a real `StreamableHttpService` smoke test
(`rmcp_adapter.rs:208-404`). Gaps: no duplicate-key/`is_bot`/future-skew
tests for `initData`; no oversized-token/JWKS, tiny-modulus, `nbf`-future or
`typ` mismatch OIDC tests (B8-D01/D02); no storage-failure injection
(mid-mint, family-append windows — B8-D06/D09), no corrupt-record tests for
OAuth stores, no concurrent exchange/refresh races; axum duplicate
`Authorization` headers and malformed forms untested; identity helpers have
only 2 tests (`identity.rs:118-137`).

**teloxide-macros** — Weakest in-crate coverage: 8 tests, all rename-rule
string transforms (`rename_rules.rs:78-169`). Nothing in-crate exercises
attribute parsing errors/spans, duplicate detection, separator matching,
Default/Split/Custom parser generation, hide/aliases/descriptions,
generics, raw identifiers, hygiene collisions, or renamed-crate resolution.
Per its own `AGENTS.md:12-17` these belong to downstream compile-pass/fail
fixtures — not in B8 scope, existence unverified here (see Open questions).

**teloxide-moderation** — Thorough fake-port tests: alignment guards,
status gating, start races, unrecorded-success, warn alignment, undo
legacy-order table + exhaustive 14,400-combination invariant sweep,
redelivery idempotence (`lib.rs:1010-2199`). Gaps: duplicate targets
(B8-D21), empty batch, mid-batch store-error partial outcomes for
revoke/undo (B8-D22), cancellation (B8-D23), prepared-vs-preparation
mismatch (B8-D24), invalid `BatchTarget` serde payloads (B8-D25).

**teloxide-renderer** — Strongest suite: exhaustive all-Unicode-scalars
plain-vs-tagged equality (`render.rs:210-227`), surrogate pairs, UTF-16
blockquote offsets, passthrough reporting, render-IR attribute/link
escaping, link-destination round-trip over all 2-char inputs, separator
policies for italic/underline nesting (`markdown.rs:343-370,237-242`).
Gaps (all probe-confirmed above): `html::link` quote in URL (B8-D28),
`markdown::link` label injection (B8-D29 — current tests assert markup in
labels is *kept*: `markdown.rs:330-340`), zero-length/out-of-range/
split-surrogate entities (B8-D31), `TextMention(0)` (B8-D30), reserved
chars inside Code/Pre markdown (B8-D32), hostile CustomEmoji/DateTime
payloads (B8-D34). Crossing (non-nesting) entities are asserted to emit
crossed tags (`render.rs:288-300`) — behaviour pinned, validity unaddressed.

**teloxide-statistics** — Good edges: zero denominators, i64 extremes in
retention/day-index, non-positive horizons as missing-not-zero, ratio-of-
sums weighting, dedup/boundary days (`engagement.rs:179-337`); storage
dedup/conflict/crash-heal/concurrency/scope isolation/meta mismatch
(`storage.rs:601-920`); reputation loader/calibration bands
(`reputation.rs:166-231`). Gaps: skin-tone/ZWJ/whitespace emoji (B8-D41),
count overflow (B8-D40), negative/huge `max_offset` (B8-D39), rates > 1 and
inconsistent segment triples (B8-D38), duplicate/unknown feature names and
post-load mutation (B8-D36/D37), reversed reaction window, planted
unknown-schema meta, concurrent snapshot races. Python trainer tests were
skipped in this environment (no numpy/scikit-learn).

Cross-cutting: no `unsafe` anywhere; no fuzz/property harnesses in scope
(the renderer's all-scalars and 2-char-alphabet tests are the closest);
auth and statistics storage both rely on InMem backend tests only — real
backend (SQLite/Postgres/Redis) CAS behaviour is out of scope here.

## Open questions

1. **Renderer vs real Telegram parser behaviour** (needs Bot API authority):
   does Telegram treat `\*`/`\.` inside MarkdownV2 code/pre literally
   (B8-D32), accept spaces/newlines in bare link destinations (B8-D33), and
   honour `tg://emoji?id=` / `tg://time?…&format=` destinations as emitted
   (B8-D34)? Findings above are byte-level facts; severity of the
   user-visible corruption depends on the server parser.
2. **Are zero-length / out-of-range entities reachable from real Telegram
   updates**, or only from hand-built/deserialized entities (B8-D30/D31)?
   Determines whether `Renderer::new` must clamp or may assert.
3. **`html::link` / `markdown::link` intended safety contract**: are the
   string builders meant for trusted markup composition (B8-D28/D29 as
   documentation issues) or for user-text interpolation (as defects)?
   The HTML/Markdown twins currently differ on label escaping.
4. **Macros downstream coverage**: where do compile-fail/diagnostic-span
   tests for the derive live (presumably the `teloxide` crate)? B8 could
   not verify B8-D14–D18 mitigations there.
5. **Moderation host obligations**: must host stores dedupe duplicate
   targets inside prepare transactions (B8-D21), reconcile stuck
   `Processing` rows (B8-D23), and validate prepared expiry/action
   (B8-D24) — or should the crate enforce/document these in port contracts?
6. **Auth deployment parameters**: intended caps for OIDC token/JWKS sizes
   (B8-D01), minimum RSA modulus policy (B8-D02), and whether RFC 6749
   `Basic` client authentication is deliberately unsupported (B8-D13).
7. **Reputation loader contract** (B8-D36): enforce V1/V2 feature sets, or
   is arbitrary artifact order by design (with `feature_index` name lookup
   as the alignment mechanism)? The doc and the code currently disagree.
8. **Moderation `SenderChat` story** (B8-D27): is `TargetRef::SenderChat`
   reserved for future host use, or dead API to remove/deprecate?
9. **Statistics storage growth**: is unbounded applied-set/index growth
   accepted until V2 prefix scans exist (documented at
   `storage.rs:35-39`), and who owns pruning of `msg:`/`rx-ev:` records?
