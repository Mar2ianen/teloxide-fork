# B3-D12 fix review — `d6bfbfc3`

Independent adversarial review of `fix(outbound): B3-D12 preserve store error
in OutboxWorkerError source chain`. Reviewed against `git show d6bfbfc3` and
the candidate card in `docs/audit/candidates.md` (B3-D12, low): Display
interpolated the store error, but the manual `Error` impl had no `source()`,
so the chain was lost at the outbox worker boundary.

## Verdict

**accept-with-notes** — no blocking findings. The fix is minimal and correct:
`source()` returns the store error for `Store(..)` and `None` for the leaf
`InvalidLeaseDuration`, using the same idiom already used by
`OutboundSetLimitsError` in `types.rs`. The regression test distinguishes
pre-fix behavior and the `None` mutant is killed. Notes below are
transparency items (parallel-reviewer tree state, out-of-scope sibling
losses), not defects in this commit.

## Findings

### 1. Reproducer distinguishes (PASS)

- Pre-fix (`d6bfbfc3^`): `impl<E: Error + 'static> Error for
  OutboxWorkerError<E> {}` — default `source()` is `None` for every variant,
  including `Store(..)`. Verified by inspecting the parent blob
  (`outbox.rs:343` pre-fix).
- New test `store_error_source_is_preserved` (`outbox.rs:1967-1979`) asserts:
  `source()` is `Some`, its `Display` is the original store message
  (`"backend down"`), and `downcast_ref::<std::io::Error>()` succeeds —
  pinning the *exact concrete `E`*, not a fabricated/stringified error.
  The `InvalidLeaseDuration` arm is separately pinned to `None`.
- Mutant run by this reviewer: `Self::Store(error) => Some(error)` →
  `Self::Store(_) => None` (semantically identical to pre-fix for the
  `Store` arm) makes the test FAIL at the `expect` (line 1973,
  "store error must be exposed as source"). Restored byte-identical:
  sha256 `a6f2a907593934c5401aac91445cbcf06c901308936e05215b175fcc4db702d2`
  before and after, `git diff` empty for `outbox.rs`. Post-restore test
  re-run PASS.

### 2. Types / bounds (PASS)

- The impl bound `E: Error + 'static` is unchanged from pre-fix (same
  header, only the body gained `source()`), so no new bound is imposed on
  any caller. `OutboxStore::Error` already requires
  `Error + Send + Sync + 'static` (`outbox.rs:219`), so every real call
  site — `LeaseHeartbeat::drive`, `enqueue`, `run_once`, `run_until`,
  `execute_claimed`, `retry_or_fail`, all returning
  `OutboxWorkerError<S::Error>` — satisfies it. Compilation of the full
  lib (clippy run below) confirms this; no call-site changes were needed.
- `Some(error)` coerces `&E` to `&(dyn Error + 'static)` precisely because
  of the `'static` bound; the test's `downcast_ref::<std::io::Error>()`
  proves the returned node is the original `E` value, and `E`'s own
  `source()` chain remains reachable through it.
- `InvalidLeaseDuration => None` is correct: it is a leaf configuration
  error (`lease_for` zero, `run_once:450`) with no underlying error.
- Display (`E: fmt::Display` only) and derived `Debug` requirements are
  unchanged and still weaker than the `Error` impl bounds — pre-existing
  shape, not tightened by this commit.

### 3. Boundary completeness in `outbox.rs` / `outbound/` (PASS, with out-of-scope notes)

All store-error constructions in the worker funnel through
`OutboxWorkerError::Store` — 10 `map_err(OutboxWorkerError::Store)` sites
(drive/renew `:397`, enqueue `:443`, claim `:461`, fail-on-permanent-acquire
`:558`, begin `:578`, fail-on-exhausted `:587`, complete `:605`,
fail-on-permanent-execution `:643`, `retry_or_fail` fail/reschedule
`:663/:670`). `?` propagation (`drive`, `execute_claimed`, `run_until`) and
`run_once`'s `first_error` pass-through (`:480-481`) forward the
`OutboxWorkerError` untouched, so the source chain now reaches the caller
end-to-end. Workspace-wide grep: no downstream re-wrap of
`OutboxWorkerError` exists (only re-export in `outbound/mod.rs:27`).

Other `Error` impls in `outbound/` (grep `impl … Error for`):

- `InMemoryOutboxError` (`outbox.rs:745`, `{}`): leaf variants only
  (`Conflict`/`NotFound`/`LeaseMismatch` carry an `OutboxId`, `Poisoned`,
  `InjectedFailure`) — no wrapped error, `None` correct. Its
  `map_err(|_| InMemoryOutboxError::Poisoned)` sites discard
  `PoisonError`, which carries no inner error payload.
- `OutboundSetLimitsError` (`types.rs:618`): already returns
  `Some(error)` for `Invalid(..)` — the idiom this fix mirrors.
- `SchedulerConfigError`, `OutboundAcquireError` (`types.rs:406,646`):
  leaf enums, no wrapped `Error`; `{}` correct.
- `OutboundRequestError::Inner(_) => None` (`adaptor.rs:81-90`): deliberate
  (inner `E` is not `'static`-bounded) and documented in-code; that loss is
  candidate B3-D07, separate from B3-D12 and untouched here. Its
  `Acquire` arm correctly returns `Some(..)`.

Checked and out of B3-D12 scope (not findings against this fix):
`execute_claimed` consumes `OutboundAcquireError` and `OutboxExecutionError`
by *classification* into durable `OutboxFailureKind`s (reschedule/fail)
rather than returning them — neither is a returned worker error or a
Display-only wrapper, and `OutboxExecutionError` has no `Error` impl at all
(closed classification enum by design). `run_once` returning only the first
job error is pre-existing batch semantics; that first error is now
preserved intact including its source.

### 4. Regression (PASS)

- Diff touches only the `Error` impl body, the new test, and
  `docs/audit/defects.md`. `Display` text and derived `Debug` are
  byte-unchanged (parent vs. head `outbox.rs:328-352` compared; no
  Display/Debug lines in the diff).
- Outbox suite 19/19 PASS (see Test runs). Clippy clean with `-D warnings`.

### Notes (non-blocking)

- Display still interpolates the store message while `source()` now also
  exposes it — standard wrapper behavior (same as thiserror-style enums);
  Display is unchanged by design to avoid observable churn.
- Test runs below executed in a worktree concurrently modified by the
  parallel B3-D11 reviewer (`net/download.rs` temporary probes; `errors.rs`
  was clean by run time and was not touched by this review). The first
  test attempt failed to compile on their transient probe code; after
  their fix landed, the outbox suite ran green. Outbox-relevant code was
  at the reviewed commit throughout; the probe code is `#[cfg(test)]` in an
  unrelated module and was filtered out by the `outbox` test filter.

## Test runs

All with `TMPDIR=$PWD/target/tmp`, workdir
`/home/chechulin/Projects/teloxide-audit-wt`:

| Command | Result |
|---|---|
| `cargo test -p teloxide-core --lib outbox` | PASS — 19 passed, 0 failed (incl. `store_error_source_is_preserved`) |
| Mutant `Store(_) => None`, `cargo test -p teloxide-core --lib store_error_source_is_preserved` | FAIL as required — panicked at `outbox.rs:1973` (`expect: store error must be exposed as source`); 0 passed / 1 failed |
| Post-restore `cargo test -p teloxide-core --lib store_error_source_is_preserved` | PASS — 1 passed; `outbox.rs` sha256 identical to pre-mutant (`a6f2a907…702d2`), no diff |
| `cargo clippy -p teloxide-core --lib --all-features -- -D warnings` | PASS — clean, no warnings |

First `cargo test` attempt: compile FAIL in the parallel B3-D11 reviewer's
temporary `net/download.rs` probes (`Url::parse(format!(..))` type error,
their file, untouched by this review); rerun after their probe fix — PASS
as tabled above.
