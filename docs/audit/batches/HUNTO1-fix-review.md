# HUNT-O1 fix review — commit cd79da01

Independent adversarial review of `cd79da01 test(auth): hunt O1 — fault-injection pins for refresh mint boundaries`
(worktree `/home/chechulin/Projects/teloxide-audit-wt`, HEAD verified as `cd79da01`).
Context: `docs/audit/defects.md` row HUNT-O1. The production-code change is
documentation-only (`refresh()` doc comment, `crates/teloxide-auth/src/oauth.rs:967-975`);
the rest is test rig/pins plus the defects row. No production behavior changes.

## Verdict

accept-with-notes

The three fault-injection pins faithfully model the post-rotation mint boundaries, the
boundary-state assertions match the real persistence order, the shared
`assert_failed_mint_state` helper pins the documented fail-closed retry semantics
without depending on random token values, and the grace mutant is killed by all
three pins. Notes below are non-blocking (rig explicitness/cosmetics/scope), not
correctness defects in what is pinned.

## Findings

### 1. FailMintStorage faithfully models each boundary — PASS (with a scope note)

- `fail_fam_replace` (`oauth.rs:2875-2887`) fires only on `replace_if_version` with a
  `fam:` key. In the refresh-mint path the family necessarily already exists
  (`refresh()` loads it at `1001-1002`; `mint_token_pair_with_hashes` resolves the
  existing family at `1131-1136`), so the family append in `cas_loop`
  (`431-466`) takes the `Present` branch and the `replace_if_version` at line 448 —
  exactly the intercepted call. The flag cannot fire early: the pre-rotation
  superseded-access kill (`1041`, via `tok:` cas_loops) and the rotation CAS itself
  (`1042`, `tok:` key) are not `fam:`, so the fault lands strictly after the rotation
  commits, as intended. Scope note: the `Absent` branch of `cas_loop` (line 458,
  `insert_if_absent` for a brand-new family at initial issuance) is not covered by
  this flag — irrelevant to the post-rotation refresh scope, and the `replace`
  naming is accurate.
- `fail_tok_insert` (`2865-2866`) fires only on `tok:` `insert_if_absent`. In the
  rig state it cannot trip before the mint's access insert: the pre-mint
  access-kill cas_loops hit existing records (`Present` → replace) and skip the
  refresh record entirely (`access_only`, `1096`). The first `tok:` insert in the
  sequence is the mint's access-token insert (`1193`).
- `fail_refresh_insert` distinguishes Access vs Refresh by scanning the encoded
  value for the 16-byte window `"kind":"Refresh"` (`2867-2868`). This is correct
  for the current encoding: `TokenRecord.kind` is the first declared field
  (`184-186`), `encode` is compact `serde_json::to_vec` (`328-330`) which emits
  fields in declaration order, and unit variants serialize as `"Access"`/`"Refresh"`.
  A refresh record therefore begins `{"kind":"Refresh",…` and an access record
  `{"kind":"Access",…`. String values elsewhere cannot forge the substring (JSON
  escapes embedded quotes), and the `tok:` prefix guard keeps family/client/code
  writes out of the check entirely. The discriminator is self-guarding: if it
  matched Access, the refresh-insert test would fail at its orphan-access
  expectation; if it missed Refresh, the successor-absent assertions would fail.
  The green run confirms the encoding empirically. (Coupling to field order is
  acceptable for a test rig precisely because breakage is loud, not silent.)
- No false trigger at initial issuance: all flags are constructed `false`
  (`2909-2913`), `register_client → authorize → exchange_code` (which itself mints
  via `mint_token_pair_with_hashes`, `858-872`) completes with a refresh token,
  and each test arms exactly one flag only after the rig is built and the
  before-state captured (`3058`, `3076`, `3096`), immediately before its
  `refresh()` call. `assert_failed_mint_state` disarms all flags before its
  retry probes (`3015-3017`) — essential, since otherwise the after-grace
  `revoke_family` fam-CAS would mask `RefreshTokenReuse` with a storage error.

### 2. Boundary assertions match the real mint order — PASS

Real order in `mint_token_pair_with_hashes`: family cas_loop append pushing
access hash then refresh hash (`1167-1185`, pushes at `1178-1181`) → family
re-check (`1188-1191`) → access `insert_if_absent` (`1193`) → refresh
`insert_if_absent` (`1202`), with `?` propagation mapping the injected backend
error to `OAuthError::Storage` (`error.rs:95-98`; each test asserts
`Err(OAuthError::Storage(_))`).

- Family-append fault: the cas_loop's first `replace_if_version` fails and
  propagates (`448`); nothing is appended and no token insert is attempted. The
  test asserts `token_hashes` length unchanged (`3062-3066`) — the only
  observable evidence available (the successor access hash exists nowhere once
  the append fails), complemented by the helper's successor-refresh-absent check.
- Token-insert fault: append lands first (+2 hashes), re-check passes, access
  insert fails at `1193`, so the refresh insert is never attempted. The test
  asserts +2 (`3083`) and iterates both new hashes asserting no record exists
  (`3084-3086`) — phantom entries, correctly characterized. (Naming note: this
  test in effect pins the first, access, insert boundary since it fails first;
  combined with the third test, all three persistence points are covered.)
- Refresh-insert fault: append (+2, ordered access-then-refresh) and access
  insert land; refresh insert fails at `1202`. The test reads hashes by
  position (`3104-3105`, relying on the `1178-1181` push order — verified),
  asserts the access record exists with `kind == Access` and `!revoked`
  (`3106-3108`, a true orphan: production has no rollback), and the refresh
  record is absent (`3109`). Correct.

### 3. `assert_failed_mint_state` semantics and randomness independence — PASS (minor notes)

- Rotation stood: old record `revoked` (`3020`), `rotated_at_unix == Some(now)`
  (`3022`, production sets it pre-CAS at `1033`), `replaced_by` present
  (`3021`) and naming a hash with no stored record (`3023-3026`) — true at all
  three boundaries, each for its own reason (no inserts / access insert failed
  before refresh / refresh insert failed).
- Within-grace probe at `now` (diff 0 ≤ grace 30): plain `InvalidGrant`
  (`3030-3034`, production early-return at `1013-1016`, no `revoke_family`
  call) and family still not revoked (`3035-3038`). The probe is non-mutating,
  so the subsequent probe still measures from the original `rotated_at`.
- After-grace probe at `now + 31` (diff 31 > grace 30): `RefreshTokenReuse`
  (`3040-3044`, production `1018-1019`) and family revoked (`3045-3048`).
- Randomness independence verified: the successor hash is taken from the stored
  rotated record's `replaced_by` (`3021`), never from plaintext (none exists —
  `refresh()` returned `Err`); family/access/refresh hashes and `family_id` are
  read from stored records and compared by relative position/length, never
  hardcoded; the only plaintext used is the original refresh token from the
  initial exchange. No flake surface beyond `rand` itself.
- Non-blocking notes: (a) the rig relies on the default grace of 30 (`102`)
  via `..Default::default()` instead of setting it explicitly — raising the
  default would break the +31 probe loudly, but an explicit value would make
  the coupling self-documenting; (b) the exact `now + 30` boundary
  (`<=` vs `<`) is not probed — a `<` mutant would survive these pins (and the
  pre-existing +10/+100 grace probes) — worth an optional extra probe, outside
  HUNT-O1's mint-boundary scope; (c) dead `let _ = Ordering::Relaxed;`
  (`2972`) suppressing an unused import in `mint_fault_rig` — cosmetic;
  (d) `replaced_by` vs the family-list refresh hash are each asserted absent
  but never asserted equal to each other — both derive from the same
  precomputed `new_refresh` (`1029`/`1059`/`1159`), so this is a strengthening
  opportunity only.

The `refresh()` doc contract added by the commit is accurate: successor
plaintexts are generated as locals (`1027-1028`), only hashes are persisted,
and `TokenPair` is constructed only after both inserts succeed (`1212-1219`),
so a mint fault makes the plaintext unrecoverable and forces re-authentication;
within-grace retry cannot recover it (revoked branch returns before any mint).

### 4. Mutant — PASS

Own mutation: `let within_grace = false && record.rotated_at_unix.is_some() && …`
at `oauth.rs:1009` (backup at `target/tmp/oauth.rs.cd79da01.bak`, sha256 taken
before mutation). Result: all three pins FAILED at the within-grace assertion
(`oauth.rs:3031`, `within-grace retry: Err(RefreshTokenReuse)`), while their
boundary-specific assertions before the helper still passed — the kill is
specific to the grace logic. File restored from backup; sha256 identical before
and after (see Test runs); `git diff` for `oauth.rs` empty; post-restore run green.

## Test runs

All cargo invocations with `TMPDIR=$PWD/target/tmp` in the worktree at `cd79da01`.

- `cargo test -p teloxide-auth --lib --features storage` — PASS, 36 passed / 0 failed,
  including the three new pins:
  `refresh_mint_fault_at_family_append_fails_closed`,
  `refresh_mint_fault_at_token_inserts_fails_closed`,
  `refresh_mint_fault_at_refresh_insert_leaves_orphan_access`.
- `cargo clippy -p teloxide-auth --all-features --all-targets -- -D warnings` — PASS, clean.
- Mutant (`within_grace = false && …`), filtered run
  `cargo test -p teloxide-auth --lib --features storage refresh_mint_fault` —
  FAIL as required: 0 passed / 3 failed, each panicking at `oauth.rs:3031`
  (`within-grace retry: Err(RefreshTokenReuse)`).
- Restoration: `crates/teloxide-auth/src/oauth.rs` sha256
  `659f1a297fdb42e6354b5b97e8d850b4d1625a7e6591a89c77e9f1fc40ae2e84` before mutation,
  in the backup, and after restoration (identical); `git diff -- crates/teloxide-auth/src/oauth.rs`
  empty. Post-restore filtered run 3/3 PASS and full suite re-run 36/36 PASS.
  (Unrelated parallel worktree changes — `crates/teloxide-core/src/outbound/scheduler.rs`
  modified and `scripts/audit_inventory.py` untracked — appeared during review;
  untouched by this review and unrelated to HUNT-O1.)
