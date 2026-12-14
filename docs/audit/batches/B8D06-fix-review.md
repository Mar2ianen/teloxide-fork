# B8-D06 fix review — commit 93dc9d0d

Independent adversarial review of `fix(auth): B8-D06 propagate superseded-access
kill failures; rotation kills before CAS` (`crates/teloxide-auth/src/oauth.rs`).

## Verdict

accept-with-notes

The swallow is genuinely fixed: `revoke_token_records` attempts every hash and
propagates the first error, `revoke_family` propagates it, and rotation kills
superseded access tokens before its CAS so a kill failure aborts rotation with
the refresh token still usable. The reproducer discriminates empirically
(swallow mutant and pre-fix transplant both fail with rotation returning `Ok`).
One narrow, availability-only concurrency residual is introduced by the
kill-before-CAS reorder (Finding 2); it is fail-closed and self-healing, and
the alternative (propagate after CAS) demonstrably bricks the refresh token,
so it does not block this fix. Final: **accept-with-notes**.

## Findings

### 1. Reproducer discrimination — verified, including pre-fix failure mode

- Discriminator is sound and narrow. `encode` is compact `serde_json::to_vec`
  (`oauth.rs:328`), `TokenKind::Access` serializes as `"Access"`, so the
  15-byte needle `"kind":"Access"` matches exactly access-token record writes
  (`replace_if_version` on a `tok:` key). The rotation CAS writes a
  `"kind":"Refresh"` record and is unaffected; initial mint uses
  `insert_if_absent`, and the fault flag is only set after code exchange, so
  the only failing write in the fault window is the superseded-access kill
  `cas_loop` (for the refresh hash, the access-only closure returns `false`
  and no write is attempted). If the encoding ever changed, the needle would
  miss, rotation would return `Ok`, and the first assertion would fail loudly
  rather than silently pass.
- Swallow mutant (reviewer-applied): `Some(e) => Err(e)` replaced by
  `Some(_e) => Ok(())` in `revoke_token_records`. The test fails at the first
  assertion (`matches!(res, Err(OAuthError::Storage(_)))`, `oauth.rs:2785`)
  with `res = Ok(TokenPair { … })` — rotation proceeded despite the failed
  kill. This is precisely the pre-fix symptom, so the test pins the swallow,
  not a side condition.
- Pre-fix transplant (reviewer-applied): the test and `FailTokReplaceStorage`
  were transplanted onto `93dc9d0d^`'s `oauth.rs` (kill after the rotation
  CAS under `let _ =`, `continue` on key error in the rotation path). The
  transplanted test fails identically at its first assertion with
  `Ok(TokenPair { … })`: the parent compiles, setup/mint succeed, the
  Refresh CAS succeeds, the Access kill fails and is swallowed, mint
  proceeds. The pre-fix failure is therefore attributable to the swallow
  (rotation `Ok`, superseded access left valid), not to harness or
  unrelated breakage.
- Order mutant (reviewer-applied, kill moved inside the `Applied` branch
  with `?` kept): the first assertion passes (`Err(Storage)`), but the retry
  panics at `expect("refresh still usable after aborted rotation")`
  (`oauth.rs:2794`) with `InvalidGrant` — the CAS already burned the refresh
  token and the successor was never minted. This proves the test also pins
  the kill-before-CAS ordering, and that propagate-after-CAS is strictly
  worse (family bricked on transient backend failure).
- All mutants were applied to `oauth.rs` only and restored byte-identical
  after each run: sha256
  `ac005a60667fb4c96185f275ee7d565d8942c9dd0c34283dfb9672bc04664970`
  before, between, and after mutants; `git diff` on the file empty.

### 2. Kill-before-CAS ordering and concurrent refresh — one narrow residual race

- Idempotency on retry holds for a fixed hash list: already-revoked records
  make the closure return `false`, and `cas_loop` returns `Ok(())` without a
  write (`oauth.rs:445`); absent records hit the placeholder, whose
  `revoked: true` (`oauth.rs:1484`) also yields `false`. In practice the
  `Changed` retry rarely re-runs the kill at all: the next iteration observes
  the now-revoked refresh record and exits at the revoked/grace checks
  (`oauth.rs:996`) before reaching the kill.
- Two concurrent refreshes of the same token, common interleavings: both
  iterations snapshot the pre-rotation family (`family.token_hashes` read at
  `oauth.rs:991`, frozen in a local), both kill only the superseded access
  token (idempotent), one rotation CAS applies, the other gets `Changed`,
  loops, and returns plain `InvalidGrant` inside the grace window. The
  winner's fresh access token is untouched. Harmless.
- Narrow harmful interleaving (new with this reorder): the loser observes
  the refresh record at version `v0`, then stalls (e.g. in `load_client`);
  the winner completes rotation and mint — mint appends the successor
  access hash to the family before inserting the token records
  (`oauth.rs:1164`–`1188`). The loser then reads a post-mint family
  snapshot that includes the winner's `a1` hash, and its pre-CAS kill
  revokes `a1` if the winner's insert has landed by the time the kill
  reaches it (if not, the absent-placeholder path is a no-op). The loser's
  CAS then reports `Changed` and it exits via the grace path, but the
  winner's access token is dead on arrival. Pre-fix this was impossible:
  only the CAS winner executed the kill, after its CAS, over its pre-mint
  snapshot.
- Impact bounds: availability only and fail-closed (an extra revocation,
  never a missed one); the successor refresh token survives (`access_only`
  kills cannot touch it), so the client recovers with one extra refresh.
  It does contradict the stated grace intent ("do not punish the winner's
  fresh tokens", `oauth.rs:1004`) in that window. Proper elimination would
  need to distinguish "superseded by this rotation" from "minted by the
  concurrent winner" (e.g. a generation/issued-at field); re-observing the
  refresh version before the kill would only narrow the window. Recorded
  as a non-blocking follow-up note; not covered by any test (would need an
  interleaving hook).
- Partial-kill side effect, noted and acceptable: if some kills succeed and
  a later one fails, rotation aborts with those superseded access tokens
  already dead while the refresh token remains live. Fail-closed; the
  retry re-kills idempotently and completes the rotation.

### 3. `revoke_family` semantics — preserved, errors after attempting all

- Any-kind semantics preserved: the unified predicate
  `tok.revoked || (access_only && tok.kind != TokenKind::Access)` is
  logically identical to the old family path (`revoked ? false : true`,
  `access_only = false`) and the old rotation path
  (`kind == Access && !revoked`, `access_only = true`). Family revocation
  still revokes access and refresh records; rotation still skips refresh
  records (so it cannot revoke the token it is about to rotate, nor a
  successor).
- Attempt-all verified by inspection: key-construction errors are recorded
  in `first_error` and the loop continues; `cas_loop` errors (backend
  errors propagate immediately inside `cas_loop` at `oauth.rs:448`;
  16×`Changed` exhaustion yields `VersionConflict` at `oauth.rs:465`) are
  recorded the same way; the first error is returned after every hash was
  attempted. No `let _ =`/`continue`-swallow remains in these paths
  (remaining `let _ =` sites at `oauth.rs:427` `remove_keys` and `:919`
  scope check are pre-existing and out of scope).
- Repeat `revoke_family` is idempotent, including after a transient
  failure: the family `cas_loop` closure captures
  `hashes = fam.token_hashes.clone()` before the `fam.revoked` check
  (`oauth.rs:836`), so an already-revoked family still collects its hashes
  and re-runs `revoke_token_records`; already-revoked tokens are no-op
  `Ok`s. A retry therefore re-attempts exactly the kills that failed.

### 4. Reuse-detection path — `Storage` surfacing instead of `RefreshTokenReuse` is acceptable

- At `oauth.rs:1008`, `self.revoke_family(&record.family_id).await?`
  precedes `Err(OAuthError::RefreshTokenReuse)`. A storage failure during
  the token kills now surfaces as `OAuthError::Storage` (wire code
  `server_error`) instead of `RefreshTokenReuse` (wire code
  `invalid_grant`, `error.rs:56,62`). This is acceptable and arguably more
  correct: `revoke_family` persists `fam.revoked = true` before attempting
  token kills, so the security outcome (family dead) is already achieved,
  and any token records left unrevoked are inert because both `refresh`
  (`oauth.rs:993`) and `validate_access` (`oauth.rs:1283`) gate on
  `family.revoked`. If the family CAS itself fails, nothing is persisted
  and a retry re-enters the reuse branch and re-attempts.
- On the happy path the signal is unchanged: the existing reuse test still
  asserts `Err(OAuthError::RefreshTokenReuse)` (`oauth.rs:1677`) and passes.
  Consumers alerting specifically on reuse detection will miss the signal
  only in the storage-fault case, where a 500-class error is the primary
  fact. The same propagation now applies at the RFC 7009 `revoke` caller
  (`oauth.rs:1243`): revoking a refresh token can return `Storage` after
  the family is persisted revoked; retry through `revoke` is idempotent
  for the reasons in Finding 3. This is the intended consequence of fixing
  the cited `oauth.rs:846` site, not a regression.

### 5. Coverage residuals (non-blocking)

- Attempt-all/first-error across multiple failing hashes is verified by
  inspection only; the pinned test's family has a single failing Access
  write. `revoke_family` failure propagation and the reuse-path
  `Storage` mapping have no dedicated fault-injection test. These are
  straightforward extensions of the existing failing-backend wrapper if
  desired; the core rotation path (the candidate's locus) is pinned.

## Test runs

All runs with `TMPDIR=$PWD/target/tmp` in `/home/chechulin/Projects/teloxide-audit-wt`.
Note: HEAD advanced during the review via parallel commits (`700ab5b6`
OIDC caps, `0abcac9d` core redaction); `oauth.rs` was verified
byte-identical to the `93dc9d0d` blob throughout (sha256
`ac005a60667fb4c96185f275ee7d565d8942c9dd0c34283dfb9672bc04664970`, and
`git show 93dc9d0d:…oauth.rs` hashes to the same value), so all results
below are on the exact reviewed file.

| Command | Result |
|---|---|
| `cargo test -p teloxide-auth --features storage --lib rotation_aborts_when_superseded_access_kill_fails` (clean tree) | PASS 1/1 |
| Same, swallow mutant (`first_error → Ok`) | FAIL as expected — panic at first assertion, `res = Ok(TokenPair { … })`; mutant killed, file restored |
| Same, test transplanted onto `93dc9d0d^` `oauth.rs` | FAIL as expected — identical first-assertion panic with `Ok(TokenPair { … })`, proving the pre-fix swallow failure mode; file restored |
| Same, order mutant (kill inside `Applied`, `?` kept) | FAIL as expected — retry panics `InvalidGrant` ("refresh still usable"), proving kill-before-CAS is pinned; file restored |
| `cargo test -p teloxide-auth --features storage --lib` | PASS 33/33 |
| `cargo test -p teloxide-auth --all-features --lib` | PASS 51/51 at current HEAD (49 at `93dc9d0d`; +2 from parallel `700ab5b6` OIDC-cap tests landed mid-review) |
| `cargo clippy -p teloxide-auth --all-features --all-targets -- -D warnings` | PASS, clean |
| sha256 of `oauth.rs` after all mutants | `ac005a60…64970` restored byte-identical; `git diff` empty |
