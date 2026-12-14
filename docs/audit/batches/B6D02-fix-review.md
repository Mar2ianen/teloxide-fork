# B6-D02 fix review — commit c5db4907

## Verdict

accept-with-notes

Commit `c5db4907` replaces the axum webhook's `!=` secret comparison
(and its source FIXME) with `secrets_match` (`axum.rs:26-33`) built on
`subtle::ConstantTimeEq`, gates `subtle` behind the `webhooks-axum`
feature (`crates/teloxide/Cargo.toml:48,149`), and adds one edge to
`Cargo.lock`. Semantics are unchanged — verified by inspection against
the pre-fix expression, the committed unit test, and the existing
router accept/reject test, all green before and after the reviewer's
mutant. The constant-time claim is honest at source level: `subtle`
2.6.1's slice comparison is content-constant-time for equal lengths
and documented to short-circuit on length mismatch, which the new
code comment states. Two notes, neither a regression: (1) the
comment's length justification ("bounded to 1..=256 by `Options`
validation") only holds on the builder/generator paths — the public
`secret_token` field (still-open B6-D06) bypasses it, so a
struct-literal secret can exceed the bound and its length remains
timing-observable; (2) no test can distinguish the mutant `==`
comparison (demonstrated below), so the timing property rests on
source inspection, as is inherent to this fix class.

## Findings

### 1. Semantics unchanged — confirmed against the pre-fix expression

Pre-fix (`c5db4907^`): reject when
`secret_header.0.as_deref() != secret.as_deref().map(str::as_bytes)`.
New code (`axum.rs:340`) rejects when `secrets_match(header,
configured)` is false, with `(Some, Some) → ct_eq`,
`(None, None) → true`, mixed → `false` (`axum.rs:28-32`). For
`Option<&[u8]>` this is exactly equality: `subtle`'s slice `ct_eq`
returns 1 iff lengths are equal and every byte matches (subtle 2.6.1
`src/lib.rs:313-331`). Case-by-case:

- `None`/`None` → accept (unchanged; the silently-insecure default is
  B6-D01, explicitly out of scope here).
- `Some`/`Some` equal → accept; any mismatch (content or length) →
  `false` → 401 (`axum.rs:341`).
- Header absent with a configured secret, or present with none →
  `false` → 401 in both directions (unchanged).

Extractor order is untouched by the diff:
`XTelegramBotApiSecretToken::from_request_parts` (`axum.rs:487-509`)
still removes the header and runs `check_secret` (length 1..=256,
charset `A-Za-z0-9_-`; `webhooks.rs:189-203`) **before** the handler
body runs, mapping failures to 400. So an invalid-length/charset
header never reaches `secrets_match` (400, as before — it reveals
only facts about the attacker's own header), a valid one arrives as
`Some`, an absent one as `None`. The committed
`secrets_match_semantics` test (`axum.rs:516-527`) pins all eight
cases above except the trivial `Some("")/Some("")`; that case is
rectified by inspection (vacuous loop → equal, same as `==`) and is
unreachable through the extractor anyway (empty headers fail
`check_secret`). The pre-existing `webhook_router_merges_with_
application_state` test (`axum.rs:573-584`) still pins the wire
behavior: wrong secret → 401 with nothing reaching the listener,
correct secret → 200 and delivery.

### 2. Constant-time claim — honest, with the length caveat stated in code (note)

- `subtle` 2.6.1 slice `ct_eq` (`src/lib.rs:289-332`) documents and
  implements a short-circuit on length mismatch (`:294-297`,
  `:318-320`); for equal lengths it folds **all** byte comparisons
  with `&=` and no content-dependent branch. The fix comment
  (`axum.rs:20-25`) says exactly this: "content-constant-time, not
  length-hiding". The commit message likewise claims only removal of
  the prefix leak. Honest.
- Residual length leak, note 1: because unequal lengths return
  immediately while equal lengths iterate the whole slice, a timing
  oracle distinguishes "guess length equals configured length" —
  i.e. the configured secret's **length** is observable. The comment
  justifies this via "`Options` validation" bounding secrets to
  1..=256, but that validation exists only on the builder path
  (`Options::secret_token`, `webhooks.rs:116-120`; generated tokens
  are 32 chars, `:173-187`). `Options.secret_token` is a pub field
  (`webhooks.rs:60`, the still-open B6-D06 bypass class), and
  `axum_no_setup_with_queue_capacity` moves it into state without
  re-validating (`axum.rs:405`). A struct-literal secret outside
  1..=256 (or with invalid charset) therefore sits outside the
  justification. Pre-existing exposure, not a regression from this
  commit — but the comment's justification is only as strong as
  B6-D06's fix, and should be read that way.
- The `match` arms branch on presence (`None` vs `Some`) only, which
  the 200/401 status differential already exposes independently
  (pre-existing; B6-D01 territory). `bool::from(Choice)` at the end
  of the comparison is the usage `subtle` itself prescribes
  (2.6.1 `src/lib.rs:138-157`) — the oracle is the status code, as
  with any equality check.
- No other secret comparison exists in the webhook paths: grep over
  `crates/teloxide/src/update_listeners` finds this single site; there
  is no warp/rocket/actix implementation in the tree (only the
  `// TODO: ... warp` comment at `webhooks.rs:143`). The FIXME is
  gone with the `!=`. (For completeness, `teloxide-auth`'s two
  `ct_eq` uses — `oauth.rs:337`, `telegram.rs:37` — are unrelated
  and already constant-time.)
- Caveat, proportionate to a low-severity network-adjacent finding:
  the guarantee is by-construction from `subtle`'s source, not
  empirically measured; `subtle` itself warns that debug builds
  carry secret-dependent `debug_assert`s and that constant-time
  behavior is a deployment property (2.6.1 `src/lib.rs:28-53`). No
  timing measurement was attempted by the author or this reviewer.

### 3. Feature graph and lockfile — confirmed

- `webhooks-axum = ["webhooks", "axum", "tower", "tower-http",
  "subtle"]` (`Cargo.toml:48`) and
  `subtle = { version = "2", optional = true }` (`Cargo.toml:149`) —
  same implicit-feature idiom as the neighbouring `axum`/`tower`
  entries, and the same major version requirement as
  `teloxide-auth`'s `subtle = "2"` (`crates/teloxide-auth/Cargo.toml:37`).
- `Cargo.lock` diff is exactly one added line (`+ "subtle",` in
  teloxide's dependency list); the `subtle` package itself is
  unchanged at 2.6.1 with identical checksum before and after the
  commit (verified against `c5db4907^` and `c5db4907`), i.e. the
  already-present crate (via teloxide-auth) gains an edge, no new
  crates.
- `cargo tree -p teloxide --features webhooks-axum -i subtle` shows
  `subtle v2.6.1` directly under teloxide. Without the feature —
  `--no-default-features`, and also `--features webhooks` alone —
  `subtle` is absent from teloxide's graph (grep: no match). A
  no-feature build compiles (Test runs).

### 4. Mutant (`==` for `ct_eq`) — survives both tests, as expected; restored byte-identical (note)

Replacing `bool::from(header.ct_eq(configured))` with
`header == configured` in `secrets_match`:

- `secrets_match_semantics` — **PASS** (1 passed). Expected: the
  mutant is semantically identical; no functional test can detect a
  timing-only difference.
- `webhook_router_merges_with_application_state` — **PASS**
  (1 passed, 401 on wrong secret / 200 + delivery on correct secret),
  i.e. the router accept/reject behavior is green under both
  implementations, confirming the fix changed no observable
  semantics.

Note 2 (coverage honesty): consequently, *no existing or committed
test would catch a regression back to `!=`* — the constant-time
property is pinned only by the source-level use of `ct_eq` at
`axum.rs:29`. (The mutant build also emitted the expected
`unused_imports` warning for `ConstantTimeEq`; clippy `-D warnings`
on the restored tree guards that accidentally, not deliberately.)
This is inherent to timing fixes and not a blocker for a low-severity
candidate, but the unit test's comment ("behaviour must be identical
to equality, only the comparison is constant-time", `axum.rs:517-518`)
should not be read as pinning the constant-time half.

Restoration: sha256 of `axum.rs`, `crates/teloxide/Cargo.toml`, and
`Cargo.lock` recorded before the mutant
(`442186e2…`, `84de5c30…`, `a49dfe87…`); after reversing the edit,
`sha256sum -c` reports all three intact and `git diff` on those
paths is empty. `dispatcher.rs` was not touched. `Cargo.toml` was
never edited (recorded only to prove it stayed untouched).

## Test runs

All runs in the shared worktree at `c5db4907` (+ the docs commit
`0935e236` on top, which does not touch these paths),
`TMPDIR=$PWD/target/tmp`:

- `cargo test -p teloxide --features webhooks-axum --lib axum` —
  **PASS**, 15 passed / 0 failed (includes `secrets_match_semantics`,
  `webhook_router_merges_with_application_state`, the queue/quarantine
  tests, and 6 lifecycle tests). Re-run after mutant restoration —
  **PASS**, 15/15 again.
- Mutant (`==` in `secrets_match`): `secrets_match_semantics` —
  **PASS** (expected, note 4); `webhook_router_merges_with_
  application_state` — **PASS** (green before and after, as required).
  Restored byte-identical (sha256 verified, Finding 4).
- `cargo check -p teloxide --no-default-features` — **PASS**
  (compiles without `webhooks-axum`; subtle absent per `cargo tree`).
- `cargo clippy -p teloxide --features webhooks-axum --lib --
  -D warnings` — **PASS** (clean); also `--lib --tests` — **PASS**
  (clean, covers the new test code).

Disclosure: during the review, a concurrent session's uncommitted
modification to `crates/teloxide-core/src/adaptors/trace.rs`
(unrelated to the webhook paths; `dispatcher.rs` untouched by this
reviewer) was present in the shared worktree. It was neither edited
nor relied upon; the runs above exercised the sha256-verified
`axum.rs`/`Cargo.toml`/`Cargo.lock` exactly as committed in
`c5db4907`.
