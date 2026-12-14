# B8 independent review — small crates (auth, macros, moderation, renderer, statistics)

Reviewer role: independent adversarial re-check of
`docs/audit/batches/B8-small-crates.md` (B8-D01…B8-D43) against the **current**
code, not only against B8's baseline `00e24f93`.

- Worktree: `/home/chechulin/Projects/teloxide-audit-wt`
- B8 baseline: `00e24f9368979b7c1a6fbe8ef62916ee4bb45b58`
- Coordinator rebase point: `60ef6e74`. Current HEAD during this review
  advanced by docs-only audit commits (`0a2fb2bf` → `71c03b6f`);
  `git diff 60ef6e74..HEAD -- crates/teloxide-{auth,macros,moderation,renderer,statistics}`
  is empty, so all line numbers below are the `60ef6e74` code lines.
- Material code changes between `00e24f93` and `60ef6e74` in scope are confined
  to `teloxide-macros` (name/alias uniqueness, rename/separator validation,
  missing-direct-dependency diagnostic, borrowed parsers) and
  `teloxide-renderer` (`Renderer::try_new`, saturating offsets, `decimal_len`
  guards, indexed blockquote newline scan) — see
  `git log --oneline 00e24f93..60ef6e74 -- crates/teloxide-macros crates/teloxide-renderer`
  (e.g. `72ec6d17`, `6c445647`, `7c731b13`, `34f6380c`, `fc95823e`, `faea54ef`).
  `teloxide-auth`, `teloxide-moderation`, and `teloxide-statistics` sources are
  unchanged between the two bases, so their B8 line numbers still hold verbatim.

Verdict definitions used below:

- **Confirmed** — the defect holds at current HEAD, at the cited lines.
- **Corrected** — the mechanism is real but B8's scope/severity/line claims are
  materially incomplete or overstated at current HEAD (including "fixed
  upstream in the rebase, residual remains"). The correction is stated.
- **Refuted** — the claim does not hold. **No whole finding is refuted**;
  several *subclaims* are (listed under the relevant D-item).

Method: every D-item was checked with at least one `read`/`grep` at current
HEAD (full reads of `oidc.rs`, `identity.rs`, `oauth.rs:1-1350`,
`telegram.rs`, `axum_adapter.rs`, `rmcp_adapter.rs`, all of
`teloxide-macros/src`, `teloxide-moderation/src/lib.rs:1-1349`,
`teloxide-renderer/src/{html,markdown,render}.rs`,
`teloxide-renderer/src/render/{tag,html,markdown,literal_policy,helper}.rs`,
`teloxide-statistics/src/{reputation,engagement,sentiment,format,storage}.rs`).
Renderer hypotheses were re-probed by executing a temporary example (removed
afterwards); macro hypotheses by a temporary downstream test in
`crates/teloxide/tests/` (removed afterwards). Official Telegram formatting
rules were fetched from `https://core.telegram.org/bots/api/formatting.md`
and are compared in the next section.

Verification run at current HEAD (`TMPDIR=$PWD/target/tmp`):

- `cargo test -p teloxide-auth -p teloxide-macros -p teloxide-moderation -p teloxide-renderer -p teloxide-statistics --all-features --lib`
  → **PASS**: auth 48, macros 8, moderation 23, renderer **54** (B8 saw 45;
  `try_new` tests added), statistics 36 (169 total).
- Renderer probe (temporary example, since deleted) reproduced B8-D28…D34
  byte-for-byte at current HEAD; outputs are quoted per item below.
- Macro probe (temporary test, since deleted) — see B8R-01/B8R-02.

## Summary by group

| Group | Confirmed | Corrected | Refuted | Items |
|---|---|---|---|---|
| teloxide-auth (D01–D13) | 12 | 1 (D06 scope) | 0 | D01–D05, D07–D13 confirmed; D06 corrected |
| teloxide-macros (D14–D19) | 2 | 4 | 0 | D16, D19 confirmed; D14, D15, D17, D18 corrected (largely fixed in rebase) |
| teloxide-moderation (D20–D27) | 7 | 1 (D22 scope) | 0 | D20, D21, D23–D27 confirmed; D22 corrected |
| teloxide-renderer (D28–D35) | 5 | 3 | 0 | D28, D29, D32–D34 confirmed; D30, D31, D35 corrected (`try_new` fixes) |
| teloxide-statistics (D36–D43) | 8 | 0 | 0 | D36–D43 all confirmed |
| **Total** | **34** | **9** | **0** | 43 |

Subclaims refuted/fixed by the rebase (whole findings survive in corrected
form): D15 "multichar `command_separator` changes splitn semantics" (multichar
separators are a documented feature, `splitn(2, sep)` handles them);
D30 "panics on `ilog10(0)` / overflow" (fixed in `Renderer::new` itself);
D35 "rescans UTF-16 per blockquote" and "allocates a String per DateTime tag"
(both fixed). Details per item.

## Renderer escaping vs official Telegram formatting documentation

Fetched authority: Bot API "Formatting options"
(`https://core.telegram.org/bots/api/formatting.md`), MarkdownV2-style and
HTML-style notes. Relevant rules:

- **HTML**: "All `<`, `>` and `&` symbols that are not a part of a tag or an
  HTML entity must be replaced" with `&lt;`/`&gt;`/`&amp;`; named entities
  supported are only `&lt;`, `&gt;`, `&amp;`, `&quot;` (plus numeric entities).
- **MarkdownV2**: (1) any char with code 1–126 can be escaped with `\` anywhere;
  (2) inside `pre`/`code`, all `` ` `` and `\` must be escaped; (3) inside the
  `(...)` part of an inline link / custom emoji, all `)` and `\` must be
  escaped; (4) in all other places `_ * [ ] ( ) ~ \` > # + - = | { } . !`
  must be escaped.
- **Date-time format** must match `r|w?[dD]?[tT]?`.
- **Nesting**: entities sharing characters must be fully contained; formatting
  entities may not contain/be part of `pre`/`code`; `blockquote`/
  `expandable_blockquote` may not nest.

Comparison with current code:

| Policy | Code | Matches TG doc? |
|---|---|---|
| HTML text `&<>` → entities | `render/literal_policy.rs:30-37` (`html_escape_kind`), used by `html.rs:131-139` | **Yes**, exactly the three required entities. |
| HTML attribute additionally `"` → `&quot;` | `render/html.rs:98-108` (`write_attribute`); builder `html.rs:100` in `code_block_with_lang` only | **Yes where applied** — `&quot;` is a supported named entity. **No** in `html::link` (D28), the one attribute context that reuses text escaping. |
| MarkdownV2 plain text reserved set | `render/literal_policy.rs:3-25` (`markdown_reserved`: `! # ( ) * + - . = > [ \ ] _ \` { \| } ~`) | **Yes** — rule (4) set plus `\` (rule 1). |
| MarkdownV2 code/pre standalone | `markdown.rs:187-195` (`escape_code`: only `` ` ``, `\`) | **Yes**, exactly rule (2). |
| MarkdownV2 code/pre via Renderer IR | `render.rs:327` applies plain-text writer (`render/markdown.rs:24`) to every char, no code context | **No** — over-escapes beyond rule (2) (D32). Byte-level divergence is certain; whether the server unescapes `\.` etc. inside code is B8's own open question 1 (rule 1 vs rule 2 tension). |
| MarkdownV2 link destination, IR | `render/markdown.rs:102-109` escapes only `\`, `)` | **Minimum of rule (3)**; space/newline/control/`(` unescaped (D33 — parser-dependent impact). |
| MarkdownV2 link destination, standalone | `markdown/link_destination_policy.rs:2-4` escapes `` ` ``, `)`, `\` (`markdown.rs:154-181`) | **Superset** of rule (3); diverges from IR (D33). If the server only unescapes `)`/`\` inside `(...)`, `\`` stays literal and corrupts backtick URLs. |
| `tg://emoji` / `tg://time` destinations (IR) | `render/markdown.rs:76-98` | **No** for CustomEmoji id (verbatim, violates rule 3 — D34); DateTime format escapes only `)`/`\`, `&` forges a query parameter (D34), and the format regex is not enforced anywhere (B8R-04). The HTML twins escape both (`render/html.rs:70-95`). |
| Link label text | IR escapes reserved chars as text; builders `markdown::link` inserts label verbatim (`markdown.rs:90-92`) | **No** for the standalone builder when the label is literal user text (D29); `[*label*](…)` nested-markup use is pinned by test (`markdown.rs:330-340`) and arguably intended for markup composition. |

Bottom line: the *central* policies (HTML text, MarkdownV2 plain text,
standalone code escaping, IR link destination minimum, attribute `&quot;`)
match the official doc. Every confirmed renderer defect is a place where one
path silently deviates from its own sibling path or from the doc minimum
(D28 attribute, D29 label, D32 code context, D33 dual destination policy,
D34 unescaped `tg://` payloads).

## teloxide-auth

- **B8-D01 (Medium) — Confirmed.** JWKS is fully parsed before any size check:
  `serde_json::from_str` at `oidc.rs:132-133`, the 1..=32 key-count check only
  at `oidc.rs:134-135` (after parsing an arbitrarily large `keys` array), and
  `n`/`e` are fully base64-decoded at `oidc.rs:158-159` before the post-trim
  caps at `oidc.rs:162-168`. `verify_id_token` (`oidc.rs:191-223`) imposes no
  length cap on the token or any segment before decoding header
  (`oidc.rs:203`), signature (`oidc.rs:214`), and payload (`oidc.rs:222`),
  and copies the signing input at `oidc.rs:215`. Contrast `telegram.rs:158-160`
  (8 KiB `initData` cap), exactly as B8 stated. Mitigant B8 already noted:
  JWKS is a consumer/trusted document; the token path is the
  attacker-controlled one.
- **B8-D02 (Low) — Confirmed.** The loader enforces only maxima
  (`n ≤ 1024` bytes, `e ≤ 64` bytes after trim, `oidc.rs:162-168`) before
  `PublicKey::new` at `oidc.rs:174-175`; there is no minimum modulus length
  and no exponent sanity check (odd, ≥ 3) in this crate. (Whatever the `rsa`
  crate itself rejects internally, this crate adds nothing.)
- **B8-D03 (Low) — Confirmed.** `IdentityProvider<str>::verify` for OIDC
  passes `expected_nonce = None` (`oidc.rs:279-283`); the comment at
  `oidc.rs:280-281` documents it at the impl, but the trait itself
  (`identity.rs:63-73`) carries no nonce obligation, so a consumer using the
  trait in a nonce-issuing flow silently loses replay binding, as B8 said.
- **B8-D04 (Low) — Confirmed.** `random_token(0)` returns `""`;
  `random_token` draws one `rand::random::<u8>()` per byte into a `Vec`
  (`identity.rs:105-109`); `sha256_hex` formats one `String` per byte
  (`identity.rs:112-116`). All internal callers pass 16/32 (grep:
  `oauth.rs:550,552,607,656,877,879,948,1030-1031`). Public-API footgun +
  needless RNG calls, as stated.
- **B8-D05 (Medium) — Confirmed.** `FamilyRecord.token_hashes` (`oauth.rs:206`)
  is append-only: `mint_token_pair_with_hashes` pushes 2 hashes per pair
  (`oauth.rs:1147-1150`), entries are never pruned, and every rotation calls
  `revoke_family_access_tokens` over the *entire* history
  (`oauth.rs:1040`, loop at `oauth.rs:1067-1081`; each entry costs a CAS
  observe+decode even when the closure then no-ops). O(n) per rotation /
  O(n²) over the 90-day default family life (`oauth.rs:101`), plus the record
  clone at `oauth.rs:836`. B8's analysis is exact.
- **B8-D06 (Medium) — Corrected (scope).** The `let _ =` swallowing is real in
  both places B8 cites (`oauth.rs:848-857` in `revoke_family`,
  `oauth.rs:1070-1079` in `revoke_family_access_tokens`, the latter also
  swallowing key construction at `oauth.rs:1069`). **Correction:** for
  `revoke_family` specifically, impact is largely mitigated — the family
  record itself is flipped under a propagating CAS (`oauth.rs:832-845`, `?` at
  `:845`), and both `validate_access` (`oauth.rs:1262-1264`) and `refresh`
  (`oauth.rs:1006-1008`) reject on `family.revoked` regardless of per-token
  CAS outcomes. The unmitigated case is the one that matters and B8's main
  claim: rotation (`oauth.rs:1039-1040`) does **not** revoke the family, so
  if the best-effort access-token revocation exhausts its 16 CAS retries
  (`oauth.rs:441`) or hits a storage error, the superseded access token
  remains valid until expiry, contradicting the documented contract at
  `oauth.rs:976-978`. Severity Medium stands for rotation; the
  `revoke_family` half is Low.
- **B8-D07 (Low) — Confirmed.** `bot_authorization_result` mints the code via
  `mint_authorization_code` (which inserts a `CodeRecord`,
  `oauth.rs:622-626`) *before* the take-once CAS (`oauth.rs:806-818`, comment
  at `:806-807` admits losers discard theirs). Every losing poll and every
  16-retry-loop iteration (`oauth.rs:789`) leaves an orphan code record;
  nothing in the core prunes them.
- **B8-D08 (Low) — Confirmed.** `begin_bot_authorization` writes
  pending/confirm/lookup sequentially (`oauth.rs:676-704`); handled errors
  trigger best-effort cleanup (`oauth.rs:686-702`, itself ignoring failures
  at `oauth.rs:427`), but a crash between inserts leaves `confirm-pending`
  without a lookup, and the poll returns `Pending` for a missing lookup
  unconditionally (`oauth.rs:784-785`) — `PendingAuthorize`
  (`oauth.rs:1321-1325`) stores no expiry, while the expiry check at
  `oauth.rs:797` is unreachable without the lookup. "Pending forever" is
  accurate for crash (not handled-error) windows.
- **B8-D09 (Low) — Confirmed.** Family append precedes token inserts
  (`oauth.rs:1135-1160` before `:1161-1180`); the post-append re-check at
  `oauth.rs:1157-1160` is an additional dangling-hash window B8 did not spell
  out (revoked-in-between ⇒ hashes appended, no token records). Refresh-insert
  collision after access insert (`oauth.rs:1168-1176`) leaves a half-pair.
  Validation of missing token records stays fail-closed
  (`oauth.rs:992,1254`), as B8 said.
- **B8-D10 (Low) — Confirmed.** The "unreachable" fallback concatenates
  `code`/`state` unencoded at `axum_adapter.rs:313-322`, while the main path
  percent-encodes via `query_pairs_mut` (`axum_adapter.rs:305-312`, comment
  `:301-304`). Reachability requires breaking the core invariant (exact match
  against registration-validated URIs, `oauth.rs:584` + `:344-361`) — B8's
  framing is correct; severity Low stands.
- **B8-D11 (Low) — Confirmed.** `OAuthConfig::validate` (`oauth.rs:70-90`)
  checks only non-empty-trimmed issuer (message claims "absolute identifier"
  at `oauth.rs:72` but nothing parses it), positive TTLs, grace ≤ 3600,
  non-empty scope list. No absolute-URL parse, no per-token scope validation
  (duplicates, embedded whitespace, empty entries all pass), and discovery
  then interpolates the raw issuer (`oauth.rs:1298-1301`). Strengthening
  detail B8 missed: an entry like `"a b"` in `supported_scopes` *passes*
  registration-time checks (the join+normalize at `oauth.rs:541` splits it)
  but can never pass authorize-time checks, because `check_scopes` compares
  requested tokens against the verbatim entries (`oauth.rs:474-480`) — such a
  scope is registrable yet unusable.
- **B8-D12 (Low) — Confirmed.** Module doc promises messages "never embed …
  stored records" (`error.rs:3-4`), but `OAuthError::Storage`'s `Display`
  embeds the backend error (`error.rs:77-78`). The axum adapter sanitises to
  `server_error` (`axum_adapter.rs:85-90`); core-only consumers logging
  `Display` (also reachable via `source()`, `error.rs:84-92`) leak backend
  detail. Doc/behaviour drift exactly as described.
- **B8-D13 (Info) — Confirmed.** Bearer parsing is duplicated
  (`axum_adapter.rs:145-159` vs `rmcp_adapter.rs:157-168`, the latter adding
  `.map(ToOwned::to_owned)` at `:165`). Discovery advertises only
  `client_secret_post`/`none` (`oauth.rs:1292-1295`) and the token handler
  requires form `client_id`, ignoring `Authorization: Basic` entirely
  (`axum_adapter.rs:350-355`) — RFC 6749 Basic auth interop gap as stated.
  PKCE charset `-. _` only (`oauth.rs:369-370`) is stricter than the verifier
  charset (`oauth.rs:378-379`, allows `.`/`~`) and RFC 7636; harmless for
  S256 (base64url) challenges. Addendum: the accepted challenge *length*
  range 43..=128 (`oauth.rs:368`) is also broader than any S256 output
  (always 43 chars), so length-44..128 challenges are minted at authorize
  time but can never verify — same "stricter/looser than spec" class, no
  security impact.

## teloxide-macros

- **B8-D14 (Medium) — Corrected (largely fixed in rebase; residual = B8R-01).**
  At `00e24f93` this was fully accurate; at current HEAD most of it is fixed:
  final prefixed-name + alias uniqueness is validated with spanned errors
  (`bot_commands.rs:119` call, `:156-206` implementation; comment `:147-155`
  documents the intended semantics, including deliberately allowing the same
  bare name under different prefixes); empty/`@`/separator-containing names
  and aliases are rejected (`command.rs:75-103`); intra-variant self-aliases
  and repeated aliases are deduped at `command.rs:92-100`. Residual gaps B8's
  fix sketch would still catch: (a) uniqueness is keyed on the *prefixed*
  name, so the Telegram **registration** namespace (prefix stripped,
  `command_name.rs:6-8`) can still collide — probe-verified, see B8R-01;
  (b) a name containing a space/newline passes when the configured
  `command_separator` is not `" "` (validation at `command.rs:76-79` only
  rejects `@` and the separator substring) — probe-verified in B8R-01, the
  resulting `BotCommand { command: "foo bar" }` is not a legal Telegram
  command name. Medium → Low residual.
- **B8-D15 (Medium) — Corrected (partially fixed; one subclaim refuted).**
  Fixed since B8: empty `command_separator` is rejected
  (`command_enum.rs:51-55`). **Refuted subclaim:** "multichar
  `command_separator` changes `splitn(2, …)` semantics" — multichar
  separators are a documented feature (`command_separator = "sep"` examples)
  and `splitn(2, &str)` (`bot_commands.rs:289`) handles them correctly; not a
  defect. Still true: **empty `separator`** is accepted (`command_attr.rs:201`
  → `match_separator` `command_attr.rs:243-244` assigns verbatim) and
  tokenises per character — probe: `EmptySep::parse("/pair ab")` →
  `TooManyArguments { expected: 2, found: 4 }` because `"ab".split("")`
  yields `["", "a", "b", ""]` (`fields_parse.rs:213`). Adversarial note in
  fairness to current code: downstream `crates/teloxide/tests/command_split_missing.rs:57-58,74`
  now *pins* `separator = ""` for the empty-args case
  (`"/emptyseparator"` → `Pair("", "")`), so rejecting empty outright (B8's
  suggested fix) would break a pinned compat test; the real defect is that
  non-empty input then tokenises per char instead of erroring at compile
  time. Still true and **not fixed**: `prefix` is never validated (enum
  `command_enum.rs:62`, variant override `command.rs:105`) — see B8R-02.
  Medium → Low residual.
- **B8-D16 (Low) — Confirmed.** All four subclaims still hold verbatim:
  unexpected-attribute error omits `rename_rule`, `command_separator`,
  `hide_aliases` (`command_attr.rs:213-219` lists only prefix/description/
  rename/parse_with/separator/hide/alias/aliases); duplicate-attribute error
  names no attribute (`command_attr.rs:110`); duplicate `description =`
  silently joins with `\n` (`command_attr.rs:114-123` — note multiple `///`
  doc lines legitimately use the same join path at `:127-140`, but explicit
  duplicate `description=` attributes take it too); Default-parser arity
  error is a generated `::std::compile_error!` with no useful span
  (`fields_parse.rs:144-146`).
- **B8-D17 (Low) — Corrected (largely fixed).** B8: "*any*
  `proc-macro-crate` error maps to `::teloxide`". Now
  `CrateNotFound` produces an actionable compile error
  (`bot_commands.rs:37-43`, added by `34f6380c`); only *other* lookup failures
  still fall back to `::teloxide` (`bot_commands.rs:44`, comment `:34-36`
  explains the tradeoff). Residual is a
  manifest-unavailable-context diagnostic-quality issue, not the blanket
  degradation B8 described.
- **B8-D18 (Low) — Corrected (fixed for Default/Split).** B8: "`args` is
  `.to_owned()` before matching … every parser signature takes an owned
  `String`". Now the generated parse binds `args` as `&str`
  (`bot_commands.rs:303`), Default/Split parsers borrow
  (`fields_parse.rs:159-162`: only `Custom` calls `#args.to_owned()` at
  `:160`, preserving the documented `fn(String)` custom-parser contract),
  and unit/unknown commands pay no argument allocation — the only remaining
  `to_owned()`s are on error paths (`WrongBotName`
  `bot_commands.rs:298-300`, `UnknownCommand` `:312`). Added by `fc95823e`.
  Residual: custom parsers still allocate per call, by contract.
- **B8-D19 (Info) — Confirmed.** syn-1-era parser with TODO at `attr.rs:26-34`,
  commented-out `expect_path` at `attr.rs:208-214`, joke diagnostics
  `:shrug:`/`:mag:` at `attr.rs:233-234`, recursive-descent attribute parsing
  (`attr.rs:120-161`, `257-273`). All unchanged.

## teloxide-moderation

(Source unchanged since `00e24f93`; all B8 line numbers verified exact.)

- **B8-D20 (Medium) — Confirmed.** `TargetRef` variants are `pub`
  (`lib.rs:41-44`), so `TargetRef::User(-5)` bypasses the validating
  constructors (`lib.rs:48-60`); worse, `BatchTarget::target_ref()` itself
  constructs `TargetRef::User(self.user_id)` unchecked (`lib.rs:132-134`).
  No executor accepts a `TargetRef`: warn (`lib.rs:607-632`), revoke
  (`lib.rs:767-844`), restriction (`lib.rs:886-1008`), and undo
  (`ClaimedUndo.user_id`, `lib.rs:647`) all take raw `i64` (grep:
  `TargetRef` appears only at definition, accessors, `target_ref()`, and
  tests). Invalid ids flow to the host port/Telegram unchecked.
- **B8-D21 (Medium) — Confirmed.** No duplicate-target rejection anywhere
  (grep for `duplicate|dedup|HashSet|BTreeSet` in executors: no matches).
  Restriction prepares all slots up front (`lib.rs:928-931` checks only slot
  count), so two `pending` slots for the same user both reach Telegram
  (`lib.rs:966-970`). The port contract (`lib.rs:373-379`) requires slots in
  input order but never states a host dedupe obligation.
- **B8-D22 (Medium) — Corrected (scope; core asymmetry real).** Revoke/undo
  finish errors abort with `?`, discarding accumulated outcomes
  (`lib.rs:714-723`, `lib.rs:827-836`), while restriction records
  `mark_succeeded` failure as `AppliedUnrecorded` and continues
  (`lib.rs:972-982`) and merely logs `mark_failed` failure
  (`lib.rs:985-1003`). Two corrections to B8's framing: (1) the asymmetry is
  narrower than stated — restriction *also* aborts the whole batch (losing
  prior outcomes) on `start_prepared` error (`lib.rs:962`, `?`), which B8
  attributed only to undo/revoke; (2) revoke/undo propagation is explicitly
  documented as intentional historical behaviour (`lib.rs:682-684`,
  `lib.rs:763-766`), so this is a documented design choice with a real
  partial-result-loss cost, not an oversight. `previous_action` `?`
  (`lib.rs:699`) additionally fires *before* `start_undo`, so a lookup failure
  aborts before any effect for that claim but after prior claims finished.
- **B8-D23 (Medium) — Confirmed.** Between `start_*` (row → Processing) and
  `finish_*`, a dropped future strands the row: restriction redelivery maps
  `processing` → `Uncertain` forever (`lib.rs:949-952`), revoke likewise
  (`lib.rs:806-808`), undo `start_* == false` → `AlreadyRunning`. Even
  without cancellation, a failing `mark_failed` is only logged
  (`lib.rs:997`), leaving the same stuck state. No lease/timestamp/sweeper
  obligation is stated in any port contract (`lib.rs:371-391,462-480,653-669`).
- **B8-D24 (Low) — Confirmed.** Restriction uses `prepared.expires_at` for
  both effect and outcome (`lib.rs:938-970`) without comparing it to
  `preparation.expires_at`; revoke never checks
  `prepared.action == preparation.expected_action` (`lib.rs:792-842` vs field
  at `lib.rs:447`); undo cannot cross-check `ClaimedUndo.action` at all (the
  signature `lib.rs:685-695` carries no expected action). A buggy host store
  silently changes durations/actions.
- **B8-D25 (Low) — Confirmed.** `BatchTarget` fields are `pub` with
  `Deserialize` (`lib.rs:95-101`); constructors `reply`/`numeric`/`username`
  (`lib.rs:104-122`) validate nothing (`user_id <= 0`, empty username,
  `reply()` with `Some(username)` all construct); `requested_username()`
  (`lib.rs:124-130`) is documented as returning "the normalized username"
  but normalises nothing, and `Username`+`None` silently yields `None`
  (`.then_some(...).flatten()` at `lib.rs:127-129`).
- **B8-D26 (Low) — Confirmed.** Wrong slot count is `Error::Store`
  (`lib.rs:929-931`) vs `Error::InvalidInput` for the identical misalignment
  in warn/revoke (`lib.rs:619-621`, `lib.rs:788-790`); `Error` has no
  `source()` chaining (empty `impl std::error::Error` at `lib.rs:35`);
  empty batches fall through to the store port in restriction/warn/revoke
  (vacuous alignment, `lib.rs:897-928`); mixed `actor_user_id` within a
  restriction batch is unchecked — only batch+chat equality is enforced
  (`lib.rs:919-927`), and the executor never reads `actor_user_id` at all.
- **B8-D27 (Info) — Confirmed.** `TargetRef::SenderChat` and accessors
  (`lib.rs:43,69-82`) are dead surface: module doc puts sender-chat ops out of
  scope (`lib.rs:5-7`) and every executor is user-only (see B8-D20).
  `decide_undo_claim` (`lib.rs:519-563`) accepts inconsistent snapshots:
  `existing_operation_present` with `status = Pending, kind = None` yields
  `RestrictionClaimed` (`lib.rs:538-544` — any non-`Restore` kind, including
  `None`, takes that branch); snapshot invariants are nowhere stated.
  Fail-closed enough given host trust, as B8 assessed.

## teloxide-renderer

- **B8-D28 (High) — Confirmed** (severity caveat below). `html::link`
  interpolates `escape(url)` into a quoted attribute (`html.rs:72-74`), but
  `escape()` (`html.rs:123-139`, delegating to `html_escape_kind` at
  `render/literal_policy.rs:30-37`) handles only `&<>` — its own doc states
  quotes are deliberately not escaped (`html.rs:117-119`, correct for *text*
  nodes). `&quot;` replacement exists only in `code_block_with_lang`
  (`html.rs:100`) and in the render-IR attribute writer
  (`render/html.rs:98-108`). Probe at current HEAD:
  `link("https://e.com/\"><script>alert(1)</script>", "x")` →
  `<a href="https://e.com/"&gt;&lt;script&gt;alert(1)&lt;/script&gt;">x</a>`
  — the `"` terminates the attribute early (coordinator's hint verified:
  `&quot;` only at `html.rs:100`, `escape()` at `html.rs:123`). A URL such as
  `x" onclick="…` injects arbitrary attributes into the `<a>` tag. Severity
  correction: inside Telegram's limited HTML parser this is attribute
  injection / href truncation / likely whole-message parse rejection, not
  browser XSS (`<script>` text itself is correctly escaped to entities).
  High within the builder's "Escapes the passed URL" contract
  (`html.rs:67-69`); Medium in realised Telegram impact. Fix direction
  (share `write_attribute`, reject whitespace/control in URLs) endorsed;
  `&quot;` is a TG-supported named entity, so escaping is doc-compatible.
- **B8-D29 (Medium) — Confirmed.** `markdown::link` inserts the label
  verbatim (`markdown.rs:84-96`, `push_str(text)` at `:91`); the doc promises
  only URL escaping (`markdown.rs:79-81`). Probe:
  `link("https://e.com/", "x](https://evil.example/) [y")` →
  `[x](https://evil.example/) [y](https://e.com/)` — forged destination.
  `user_mention` (`markdown.rs:101-103`) inherits it. The safe convention
  exists in-tree: HTML twin escapes label text (`html.rs:73`), and
  `user_mention_or_link` pre-escapes the name (`markdown.rs:202`). Adversarial
  caveat: nested markup in labels is a pinned feature (test
  `markdown.rs:330-340` asserts `[*label*](…)`) and most builder helpers
  document raw-markup semantics (`markdown.rs:12-15` etc.) — but `link`'s doc
  does *not* document raw-markup semantics, unlike `bold`/`italic`. Medium
  stands for user-text labels; the fix must choose escaping vs an explicit
  documented raw-markup contract.
- **B8-D30 (Medium) — Corrected (panic fixed in rebase; invalid-input garbage
  remains on the default path).** B8's panic claims no longer reproduce:
  `decimal_len` guards `ilog10(0)` (`render/tag.rs:157-162`), offsets use
  saturating addition (`render.rs:154,193,201`), and `Renderer::try_new`
  rejects overflow/out-of-bounds/zero-length/split-scalar/zero-user entities
  with a typed error (`render.rs:231-262`, tests at `render.rs:666-755`).
  Probe: `Renderer::new` with `TextMention(UserId(0))` →
  `<a href="tg://user?id=0">Bold</a>` (no panic);
  `length = usize::MAX` → `<b>Bold</b>` (no panic, no wrap).
  **Residual:** the infallible `Renderer::new` still *renders garbage* for
  such inputs (documented at `render.rs:112-117`), `try_new` is opt-in, and
  the crate's own `RenderMessageTextHelper` still uses `new`
  (`render/helper.rs:42-58`) on deserialized `Message` entities — so the
  remotely-triggerable path B8 worried about silently degrades instead of
  rejecting. Capacity `sum()` (`render/tag.rs:221`) and
  `text.len() + extra` (`render.rs:294`) remain unchecked but are now
  practically unreachable (terms are bounded by in-memory inputs).
  Medium → Low for `new` adopters of `try_new`; the helper adoption gap is
  the live issue.
- **B8-D31 (Medium) — Corrected (same pattern as D30).** `try_new` rejects
  zero-length (`ZeroLength`, `render.rs:232-234`), out-of-bounds
  (`OutOfBounds`, `:239-246`), and split-surrogate (`SplitScalar`,
  `:247-251`) entities. But `Renderer::new` behaviour is unchanged — probe:
  zero-length Bold on `"abc"` → `"</b><b>abc"` (End sorts before Start,
  `render/tag.rs:58-66`); past-end Bold (offset 10) → `"abc<b></b>"` /
  `"abc**"` (flush loop `render.rs:330-332`); split-surrogate Bold on `"😀"`
  length 1 → `"<b></b>😀"`. Helper still uses `new` (`render/helper.rs:42-58`).
  B8's probe outputs reproduce exactly on `new`; the fix is opt-in only.
- **B8-D32 (Medium) — Confirmed.** `format()` applies the plain-text writer
  to every character with no entity context (`render.rs:327`, writer
  `render/markdown.rs:24`), so Code/Pre spans escape the full reserved set.
  Probe: code text `a.b_c*d\e` + `` ` `` + `f` renders as
  `` `a\.b\_c\*d\\e\`f` `` via IR vs `a.b_c*d\\e\`f` from the crate's own
  `escape_code` (`markdown.rs:187-195`), which matches TG doc rule (2)
  (only `` ` `` and `\`). The HTML IR path is correct for code
  (`render/html.rs` text escaping `&<>` only; probe unchanged). Caveat
  carried from B8's open question 1: TG doc rule (1) ("any char can be
  escaped anywhere") makes the *server-visible* corruption parser-dependent;
  the byte-level divergence from both the doc's code rule and the crate's own
  pinned `escape_code` contract is confirmed.
- **B8-D33 (Low) — Confirmed.** Standalone `escape_link_url` escapes
  `` ` ``, `)`, `\` (`markdown/link_destination_policy.rs:2-4`); IR
  `write_link_destination` escapes only `)`, `\`
  (`render/markdown.rs:102-109`). Neither escapes space, newline, controls,
  or `(` — probe: `link("https://e.com/a b\nc(d", "t")` →
  `"[t](https://e.com/a b\nc(d)"` (raw space/newline inside `(…)`).
  `markdown::code_block_with_lang` escapes `lang` with the general text
  escaper (`markdown.rs:119-121`), so a newline in `lang` splits the fence
  header — probe: lang `"a\nb\`c"` → `` "```a\nb\\`c\ncode\n```" `` — while
  the IR strips CR/LF (`render/markdown.rs:111-121`). TG doc rule (3)
  requires only `)`/`\` in destinations, so the *impact* of raw
  space/newline is parser-dependent; the policy divergence and the
  fence-splitting are byte-facts. Note the IR `TextLink` URL is a typed
  `url::Url` (space/newline cannot survive parsing), so the practical
  exposure is the standalone builder plus the raw-string payloads of D34.
- **B8-D34 (Medium) — Confirmed.** IR markdown writes the CustomEmoji id
  verbatim (`render/markdown.rs:76-83`). Probe: id
  `"1) https://evil.example/ ("` → `"![x](tg://emoji?id=1) https://evil.example/ ()"`
  — destination closed early, forged link. DateTime format goes through
  `write_link_destination` (`render/markdown.rs:92-95`), escaping only
  `)`, `\`: probe format `"w&unix=9"` → `"![x](tg://time?unix=1&format=w&unix=9)"`
  (duplicate `unix` parameter forged); format with space/newline/backtick
  passes raw. The HTML path escapes both payloads as attributes
  (`render/html.rs:70-95`, `write_attribute` `:98-108`). Caveat: real
  Telegram ids/formats are well-formed; hostile values require hand-built or
  deserialized entities (`CustomEmojiId(String)`, format `String` accept
  anything) — same reachability caveat as D30/D31, but `try_new` (which
  exists precisely for untrusted entities) does not reject them either
  (see B8R-03/B8R-04).
- **B8-D35 (Low) — Corrected (two subclaims fixed; residuals stand).**
  Fixed since B8: the per-blockquote UTF-16 rescan is gone — newline offsets
  are indexed once up to the furthest quote end (`render.rs:147-162`) and
  sliced via `partition_point` (`render.rs:194-195`), oracle-tested against
  the old skip/take semantics (`render.rs:594-650`); the per-DateTime
  `String` allocation is gone — `decimal_len_i64` is allocation-free
  (`render/tag.rs:164-172`, edge-tested `:229-238`). Still true: `Kind::clone()`
  per tag with the FIXME intact (`render.rs:188-197`); `expect()` on length
  overflow in `markdown::link`/`escape_link_url` (`markdown.rs:88`, `:167` —
  practically unreachable, as B8 said); the many `unreachable!()`s for
  `MidNewLine` (`render/tag.rs:102,197,204,209,214` and both writers) remain
  safe only by the construction invariant that mid-tags exist solely for
  blockquote kinds (`render.rs:192-199`). Low → Info/Low.

## teloxide-statistics

(Source unchanged since `00e24f93`; all B8 line numbers verified exact,
including the python tool.)

- **B8-D36 (Medium) — Confirmed.** Module doc: "unknown feature names are
  rejected at load time" (`reputation.rs:3-6`). `load`
  (`reputation.rs:124-148`) checks only: non-empty version string, non-empty
  features with matching weight count and non-blank names, finite
  intercept/weights, calibration validity. `FEATURES_V1`/`FEATURES_V2`
  (`reputation.rs:16-43`) are never consulted anywhere in Rust (grep: only
  definitions); duplicates, unknown names, reordered names, and any version
  string load fine — the unit test itself loads `["a","b"]`
  (`reputation.rs:170-175`). Adversarial fairness note: `feature_index`
  (`reputation.rs:161-163`) and the V2 doc comment (`:28-29`, "the artifact
  declares its own order") show name-based alignment was arguably the design;
  but `score` is positional (`reputation.rs:152-158`), so a
  misordered/duplicated artifact silently yields wrong scores for positional
  callers. Doc/code contract contradiction stands either way.
- **B8-D37 (Low) — Confirmed** (one subclaim softened). `ReputationModel` and
  `Calibration` fields are `pub` (`reputation.rs:47-65`); `score` checks only
  input finiteness/length (`reputation.rs:152-155`), so post-load NaN/huge
  weights — or merely huge-but-finite weights loaded legitimately — make the
  dot product overflow to ±∞/NaN and the sigmoid saturate to a spurious
  0.0/1.0 or return `Some(NaN)` (`reputation.rs:156-157`). Softening: for
  `Calibration`, `score` re-validates the config on every call and fails
  closed to 0 (`reputation.rs:94-110`), so pub-field mutation there is
  contained; the weights/intercept half is unaffected.
- **B8-D38 (Low) — Confirmed.** `engagement_rate`/`reply_share` return ratios
  > 1.0 when numerator > denominator (`engagement.rs:10-23`, no guard);
  `segment_user` (`engagement.rs:39-50`) accepts impossible triples
  (`messages > 0, active_days = 0` → `Active`; `days_present < 14` →
  `New` regardless of `active_days`). Pure caller-trusted functions
  (`engagement.rs:3-4` says so); "document or return None" fix stands.
- **B8-D39 (Low) — Confirmed.** `retention_table` materialises one
  `Vec` of length `max_offset + 1` per cohort with no bound
  (`engagement.rs:55-86`; `max_offset = i64::MAX` hangs/OOMs, negative
  silently yields empty rows via the empty `0..=max_offset` range at
  `:70`). `cumulative_returns` rescans all users×days per horizon
  (`engagement.rs:139-177`, loop at `:154-168`).
- **B8-D40 (Low) — Confirmed.** `SentimentCounts::total`/`positivity` use
  plain `+` (`sentiment.rs:39-51`); window summation uses `+=`
  (`storage.rs:570`), reachable because per-day writers saturate at
  `u64::MAX` (`storage.rs:384,434`) and then sum across days. Debug panic /
  release wrap on corrupt or adversarial stored data. Addendum B8 missed:
  `SentimentCounts::add` itself uses `+= 1` on `pub` fields
  (`sentiment.rs:30-36`) — same class, same fix (`saturating_add`, as the
  storage writers already do).
- **B8-D41 (Low) — Confirmed.** Matching is exact-string after stripping only
  U+FE0F (`sentiment.rs:54-75`): skin-tone variants (`👍🏽` — U+1F3FD is not
  stripped), unlisted ZWJ forms, and whitespace-padded emoji classify
  `Unknown`, skewing aggregates. `skeleton` allocates a `String` per call
  (`sentiment.rs:55-57,62`) and membership is a linear scan over
  27+13+33 = 73 table entries (`sentiment.rs:77-144`). Exact-match is
  arguably the documented stance (`sentiment.rs:5-6`, unlisted ⇒ `Unknown`)
  — B8's "strip modifiers/trim *or document exact-match*" framing is the
  right one; the perf half is unconditional.
- **B8-D42 (Medium) — Confirmed.** `authors-index` is one CAS-maintained
  `Vec` with linear `contains` + full re-encode per new author
  (`storage.rs:322-333`); per-author/per-day applied sets re-encode whole
  history per ingest (`storage.rs:376-393`, `:425-437`, growth acknowledged
  at `storage.rs:35-39`); storage `cumulative_returns` does one sequential
  `get` per author then rebuilds the activity vec (`storage.rs:536-549`);
  `reaction_additions_in_window` is one sequential `get` per day over an
  unbounded caller window (`storage.rs:555-575`, doc at `:552-554` pushes
  bounding to the call site). O(N²) total for the index stands.
  Strengthening detail: `ensure_author_indexed` runs on *every* eligible
  ingest (`storage.rs:363`), not only for new authors — each message pays an
  observe+decode+linear-scan of the whole index even when already present
  (no write, but O(N) read per message).
- **B8-D43 (Low) — Confirmed** (all subclaims). Empty ids return
  `StorageError::InvalidKey` wrapped as `StatsError::Storage`
  (`storage.rs:341-343,404-406,449-451`; test-pinned at `storage.rs:871`):
  caller error conflated with backend error. `DayBoundary` ranges are
  unvalidated `pub` fields (`storage.rs:61-71` — any offset/start values are
  accepted into the meta fingerprint at `storage.rs:247-251`, so nonsense
  boundaries persist consistently rather than failing at construction).
  `first_text_chars` truncates by `char` count, splitting grapheme clusters
  (`format.rs:21-30`). `message_link` formats negative ids into broken
  `t.me/c/-…` URLs with no guard (`format.rs:10-12`; doc at `:5-7` puts the
  burden on the caller). Python trainer docstring says "nine FEATURES_V2
  names" (`tools/train_reputation.py:5`) over a 12-name list (`:23-36`).
  Same-class addendum: `user_link` (`format.rs:15-17`) likewise accepts
  negative user ids unguarded.

## Missed findings (not in B8)

- **B8R-01 (Low, macros) — Registration-namespace duplicates pass uniqueness
  validation.** `validate_command_uniqueness` keys on the *prefixed* name
  and explicitly allows the same bare name under different prefixes
  (`bot_commands.rs:151-153,166-182`), but `bot_commands()` strips the prefix
  (`command_name.rs:6-8`, applied at `bot_commands.rs:210`). Probe (temporary
  downstream test, removed): variants `#[command(prefix="/", rename="foo")]`
  and `#[command(prefix="!", rename="foo")]` compile cleanly and
  `bot_commands()` returns two `BotCommand { command: "foo", … }` entries —
  a duplicate registration Telegram will reject/merge unpredictably, while
  parse (`/foo` vs `!foo`) and descriptions (`/foo\n!foo`) look fine.
  Related residual from B8-D14: with a non-space `command_separator`,
  `rename = "foo bar"` compiles and registers the illegal BotCommand name
  `"foo bar"` (probe-verified; validation at `command.rs:75-90` knows only
  `@` and the separator substring, not whitespace/control or BotCommand
  charset/length rules). Fix: validate uniqueness additionally over
  `registration_name` for description-enabled commands, and validate final
  names against the Telegram BotCommand name rules the registration will
  impose.
- **B8R-02 (Low, macros) — `prefix` is never validated.** Neither the enum
  prefix (`command_enum.rs:62`) nor the per-variant override
  (`command.rs:105`) is checked for `@`, whitespace, the command separator,
  or control characters, and both spans are dropped before `Command`
  construction (only the merged `String` survives, `command.rs:105-112`), so
  a spanned diagnostic would first require retaining the span from
  `CommandAttrs.prefix` / `CommandEnum`. Probe: `prefix = "@"` compiles, then
  every message is unreachable — `parse("@foo", "bot")` →
  `WrongBotName("foo")` because `@foo` is consumed by the
  `split_once('@')` bot-name logic (`bot_commands.rs:292-300`) instead of
  matching the prefixed command. A prefix containing a space or the
  command separator is likewise unreachable via the `splitn(2, …)` header
  split (`bot_commands.rs:289`). This is the still-live half of B8-D15.
- **B8R-03 (Low, renderer) — `try_new` does not validate Telegram entity
  nesting rules.** The new checked constructor validates ranges, scalar
  boundaries, and text-mention ids (`render.rs:231-262`) but accepts
  entity combinations the official formatting doc forbids. Probe (all
  `try_new(..) == Ok`): crossing Bold(0..4)+Italic(2..6) →
  `"<b>ab<i>cd</b>ef</i>"`; Bold containing Code →
  `"<b>ab<code>cd</code>ef</b>"`; nested Blockquote →
  `"**>ab**>cdef"`. Crossing output is even pinned as expected behaviour by
  the existing test (`render.rs:442-445`). Entities arriving from Telegram
  obey the nesting rules, so exposure is hand-built/deserialized entities —
  precisely the input class `try_new` exists for. Fix: extend `try_new`
  validation with containment/nesting checks (common-character containment;
  no formatting inside `pre`/`code`; no nested blockquotes), or explicitly
  document that `try_new` guarantees ranges only, not TG-valid nesting.
- **B8R-04 (Low, renderer) — DateTime format strings are not validated
  against the TG format grammar.** Officially the format must match
  `r|w?[dD]?[tT]?`. Neither writer validates it (HTML escapes it as an
  attribute, `render/html.rs:79-95`; Markdown passes it through the
  destination escaper, `render/markdown.rs:92-95`). Probe:
  format `"bogus &evil"` renders via `try_new` to
  `"![x](tg://time?unix=1&format=bogus &evil)"`. Distinct from B8-D34
  (escaping): even correctly escaped, a bogus format makes Telegram reject
  the message — and in Markdown the `&` doubles as the D34 parameter forgery.
  Fix: validate against the regex in `try_new` (and ideally in any future
  builder), falling back to omitting the format when invalid.
- **B8R-05 (Low, moderation) — Port payload structs beyond `BatchTarget` are
  equally unvalidated.** B8-D20/D25 cover `TargetRef`/`BatchTarget`, but
  `Preparation` (`lib.rs:339-348`), `RevokePreparation` (`lib.rs:442-448`),
  `WarnPreparation` (`lib.rs:569-576`), `ClaimedUndo` (`lib.rs:645-651`), and
  `PreviousAction` (`lib.rs:637-640`) are all `pub`-field bags whose
  executors check only cross-slice alignment, action-string equality
  (restriction only), and batch+chat equality (restriction only). Non-positive
  user/actor/batch/chat ids, past `expires_at`, and undrecognised action
  strings (undo/revoke paths) flow straight to the host ports. `Preparation`'s
  `actor_user_id` is never read by the restriction executor at all (cf.
  B8-D26). Same host-trust class as B8-D20/D24/D25, severity Low; the fix
  should be one consistent validation rule for intents, not per-struct
  patches.
- **B8R-06 (Low, auth) — CAS retry bounds are small, inconsistent, and surface
  as storage 500s under contention.** Loop bounds: code exchange 4
  (`oauth.rs:900`), refresh 4 (`oauth.rs:986`), code mint 4
  (`oauth.rs:606`), generic `cas_loop` 16 (`oauth.rs:441`), bot confirm/poll
  16 (`oauth.rs:732,789`) — vs 64 in statistics storage
  (`teloxide-statistics/src/storage.rs:293`). Exhaustion returns
  `OAuthError::Storage(VersionConflict)` (`oauth.rs:465,628,966,1064`),
  which the axum adapter maps to a 500 `server_error`
  (`axum_adapter.rs:81-89`). Under concurrent CAS churn (e.g. parallel
  refreshes of one family, where each competitor's successful rotation bumps
  the version), a *valid* request can thus 500 instead of succeeding or
  returning the `invalid_grant` its semantics dictate on re-observation.
  Needs only a handful of racing version changes inside one call; severity
  Low (fail-closed, retryable by the client, no incorrect acceptance), but
  the bounds deserve one documented policy rather than five magic numbers.

Findings considered and **rejected** during this hunt (for the record):
`confirmation_code` modulo bias (`oauth.rs:1440-1448` — alphabet length is
exactly 32, divisor of 256, unbiased); statistics snapshot key collisions
(`storage.rs:453-458` length-prefixing is injective); python trainer `seed`
unused (it feeds `StratifiedKFold(random_state=seed)` at
`tools/train_reputation.py:63` — actually used);
`markdown::blockquote` `\r\n` handling (cosmetic, unproven against TG
parser); axum body-size limits (axum defaults apply at the transport, core
`&str` inputs are the caller's already-materialised data — D01's token/JWKS
allocation point already covers the material case).

## Bottom line

B8 was accurate on the unchanged crates (auth except D06's scope,
moderation except D22's scope, statistics entirely) and its renderer probes
reproduce byte-for-byte today. Its main staleness is temporal, not factual:
the `60ef6e74` rebase landed fixes for the panic half of B8-D30/D31, most of
B8-D14/D15/D17/D18, and two subclaims of B8-D35 — in every case the fix is
opt-in (`try_new`), partial (prefix/registration namespace), or leaves the
documented default path (`Renderer::new`, `RenderMessageTextHelper`)
unchanged. Renderer escaping policies match the official TG doc at their
centres and deviate exactly where B8-D28/D29/D32/D33/D34 say they do.
New material: B8R-01…B8R-06 above, of which B8R-01 (macro registration
duplicates) and B8R-03 (nesting validation) are the most substantive.
