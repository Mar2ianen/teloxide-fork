# B5-D10 fix review — commit 83aa207d

Independent adversarial review of
`83aa207d28e45c018cd7a1bf6eb50046de09ec5f`
("fix(dialogue): B5-D10 get_or_default returns stored value via readback"),
against B5-D10 in `docs/audit/candidates.md` / `B5-teloxide-dispatching.md`
and the re-verification note in `docs/audit/batches/B5-reverify-next.md`
("Still open … generic-`D` postcondition gap stands", `dialogue.rs`
byte-identical on `origin/next`).

Scope of the commit (3 files): `crates/teloxide/src/dispatching/dialogue.rs`
(doc + the `None` branch of `get_or_default_with_policy`),
`crates/teloxide/tests/dialogue.rs` (one new test),
`docs/audit/defects.md` (registry line). `D: Default` bound preserved, no
`Clone` bound added, `enter`/`fresh_policy` path untouched.

Note on worktree drift: the spawning session kept committing in this
worktree during the review. The two reviewed code/test files were verified
byte-identical at the end of the review (sha256 below), and
`git diff 83aa207d HEAD` over them is empty; unrelated concurrent changes
were not touched by the reviewer.

- `crates/teloxide/src/dispatching/dialogue.rs`
  sha256 `74bb350706dc77ca1b15ebcdb0478fb1c2eb316d3a18c9c4381df089254bb93e`
- `crates/teloxide/tests/dialogue.rs`
  sha256 `38e5c75227a587fd53b365a16a290a0299b5a1152dfb5a8b3216e38517eeedcc`

## Verdict

**accept-with-notes**

The fix is correct for every shipped storage backend: on a miss,
`get_or_default_with_policy` (`dialogue.rs:245-257`) now stores one
`D::default()`, then reads it back and returns that stored value instead
of invoking `finish_return()` (a second, separately constructed
`D::default()`). The lazy fallback survives only when the read-back
errors or observes no row after a successful write, in which case the
behaviour is no worse than the pre-fix behaviour (a fresh default is
returned, not an `Err` for a call whose store succeeded). Laziness on a
hit, write-error propagation before any read-back, and the
`enter`/`fresh_policy` path are all preserved. The permanent regression
test kills the readback-removal mutant locally.

The notes below are documentation/coverage qualifications, not blockers:
the read-your-writes assumption the read-back relies on is guaranteed by
all shipped backends by implementation but is not stated in the
`Storage` trait contract, the fallback branch itself has no dedicated
test, and the read-back error is silently discarded.

## Findings

### 1. Reproducer and mutant — correct and discriminating

`CountedGetOrDefault` (`tests/dialogue.rs:459-468`) is a non-`u64`
dialogue type whose `Default` is a per-instance counter over its **own**
static, `COUNTED_GET_OR_DEFAULTS` (`AtomicU64`, line 462), distinct from
the pre-existing `State`/`NEXT_DEFAULT` and `Counted`/`COUNTED_DEFAULTS`
counters. The test
(`get_or_default_returns_the_stored_default_on_a_miss`, lines 473-488)
is the only user of that type/counter in the binary, resets it to 0
(line 475), and asserts both `returned == stored` and
`counter == 1` ("exactly one default must be constructed"). Under the
pre-fix code the stored value is `CountedGetOrDefault(1)` and the
returned second default is `CountedGetOrDefault(2)` with counter 2, so
both assertions distinguish old from new. `Relaxed` ordering is
adequate: the counter is only touched sequentially by this one test.

Mutant verification (reviewer, local): replacing the read-back match
(`dialogue.rs:254-257`) with plain `Ok(finish_return())` and running the
single test made it **fail** with exactly the reported divergence:

```
assertion `left == right` failed: returned value must be the stored value
  left: CountedGetOrDefault(2)
 right: CountedGetOrDefault(1)
```

The file was then restored from a pre-mutant copy and verified
byte-identical: sha256 before mutant, after restore, and at review end
all `74bb350706dc77ca1b15ebcdb0478fb1c2eb316d3a18c9c4381df089254bb93e`,
with an empty `git diff` for the file.

Limitation (acceptable, disclosed): the test's `FakeStorage`
(`tests/dialogue.rs:84-116`) stores a clone in a `Mutex` and returns a
clone — there is no serialization round-trip. The test therefore pins
the `Dialogue`-layer readback logic *conditional on* a
read-your-writes backend; that backends actually provide it is
established by code inspection in §2, not by this test.

### 2. Readback semantics per backend — guaranteed for shipped backends, not by the trait

The new code issues `self.get()` (i.e. `Storage::get_dialogue`) after
`update_dialogue(...).await?` succeeds (`dialogue.rs:247-256`).
For every shipped `Storage<D>` implementation this sequential
read-after-write observes the just-written row, absent a concurrent
removal/overwrite:

- **InMem** (`teloxide-storage/src/in_mem_storage.rs:59-87`): update
  inserts into the same `Mutex<HashMap<ChatId, Arc<Mutex<D>>>>`; get
  clones the entry from that same map. The insert completes before
  `Ok(())` is returned.
- **SQLite** (`sqlite_storage.rs:156-192`, helper at `:409ff`): update
  is a single `INSERT … ON CONFLICT(chat_id) DO UPDATE` executed and
  awaited on the pool (autocommit statement, no open transaction);
  get is a `SELECT … WHERE chat_id = ?` on the same pool/table. A
  following select sees the committed row.
- **Postgres** (`postgres_storage.rs:142-172` +
  `postgres_storage/queries/update_dialogue.sql` /
  `get_dialogue.sql`): same shape — single
  `INSERT … ON CONFLICT DO UPDATE` awaited in autocommit, then
  `SELECT dialogue … WHERE chat_id = $1`.
- **Redis** (`redis_storage.rs:79-110`): update is a single awaited
  `SET` (`AsyncCommands::set`, no MULTI/pipeline in the current code);
  get is a single `GET` via the pool (possibly a different pooled
  connection). Redis applies commands serially, so the `SET` reply
  precedes any subsequently issued `GET`; the shipped code has no
  replica-read routing that could lag.
- **Wrappers** `TraceStorage` (`trace_storage.rs:51-77`) and the
  `Eraser` for `erase()` (`teloxide-storage/src/lib.rs:383-403`)
  delegate `update_dialogue`/`get_dialogue` directly and inherit the
  inner guarantee.
- The V2 (`*_v2.rs`) teloxide-storage backends do not implement the
  legacy `Storage<D>` trait used by `Dialogue`, so they are out of
  scope for this method.

Caveat (note, not a blocker): the `Storage` trait
(`teloxide-storage/src/lib.rs:136-151`) only documents "Updates a
dialogue" / "Returns the dialogue" — it does **not** promise
read-your-writes. A custom backend with eventual consistency,
replica/cached reads, async write-back, or a read-back decode failure
could return `Ok(None)` (or `Err`) immediately after a successful
update with no concurrent removal at all. The code then takes the
fallback (`_ => Ok(finish_return())`, `dialogue.rs:256`) and again
constructs a second default, so stored ≠ returned reappears — but this
is exactly the pre-fix behaviour and still returns `Ok` rather than
failing a call whose store succeeded. No shipped backend was found
where get-after-update can return `None` without a race. Worth a
follow-up: state the read-your-writes assumption on `Storage` or in
the `get_or_default` docs.

Other semantics checked: a concurrent overwrite between write and
read-back returns the latest stored value (documented, and preferable
to returning a candidate that is no longer stored); a concurrent
removal falls back to a fresh default while storage is empty
(documented); the extra read happens only on the miss path (hit path
unchanged: one read), and a read is idempotent, so cancellation
between write and read-back introduces no new destructive effect.

### 3. Laziness preserved

- `prepare()` is invoked only in the `None` branch
  (`dialogue.rs:246`); the `Some(existing)` branch (line 244) returns
  without constructing anything. For the public method the outer
  closure `|| (D::default(), || D::default())` (line 229) is likewise
  only evaluated on a miss, and merely forming the inner closure
  constructs no default.
- `finish_return` remains lazy: it is dropped uncalled on read-back
  success (pinned by the counter assertion in §1 — exactly one default
  is constructed in total), and on write error the `?` at line 247
  propagates before it can be called. It is invoked only in the `_`
  fallback arm, after a successful write — same position constraints
  as before the fix.
- `MustNotDefault` tests are green (see Test runs):
  `get_or_default_does_not_construct_default_when_dialogue_exists`
  and `enter_does_not_construct_default_when_dialogue_exists` both
  pass, so a hit still constructs no default on either path.
- `enter`/`fresh_policy` untouched: the commit diff in `dialogue.rs`
  consists of the `get_or_default` doc comment and the `None`-branch
  read-back only. `resolve_enter_dialogue` and
  `fresh_policy` (`dialogue/get_or_default.rs:25-27`) are unchanged,
  and `enter` does not route through `get_or_default_with_policy`
  (its sole caller is `get_or_default`, line 229). No Lean claim is
  made for the new async read-back glue; the pure `fresh_policy`
  boundary is genuinely unchanged.

### 4. Write errors still propagate before read-back

Both the initial read (`self.get().await?`, line 243) and the store
(`update_dialogue(...).await?`, line 247) propagate with `?` before
any read-back or `finish_return()` call. The integration test
`get_or_default_propagates_write_errors` (`tests/dialogue.rs:420-427`,
`fail_update = true`, asserts `Err` and that nothing was stored) is
green — a read-back-first or error-masking implementation would fail
it. Note the deliberate asymmetry: read-back errors are *not*
propagated (`_` arm swallows `Err` and `Ok(None)` alike), which is
the documented design ("instead of failing a call whose store
already succeeded"), not an oversight in ordering.

Coverage gap (minor): no test pins the fallback branch itself. The
integration `FakeStorage`'s `fail_get` is a persistent flag that would
fail the *first* read, so there is no scripted "first read `None`,
write ok, second read fails/`None`" scenario; the fallback is covered
only by code reading (`_` matches both sub-cases identically).

### 5. Documentation vs code — honest, with minor imprecisions

The new `get_or_default` doc (`dialogue.rs:201-215`) matches the code
on the happy path: stores one default, reads it back, returns the
persisted value even for nondeterministic `Default` or backend
write-normalization; the residual race is disclosed in the same
paragraph — read-back failure or concurrent removal returns a lazily
constructed fresh default instead of failing, "in that rare race the
returned value may diverge from storage until the next read", and a
concurrent overwrite returns the latest stored value. The statements
about the preserved `D: Default` bound and the private clone-aware
`enter`/`fresh_policy` path are also accurate.

Notes (non-blocking):

1. The opening claim ("the returned value is the persisted one") is
   unconditional in the first sentence and only qualified by the
   fallback sentences that follow; read as a whole the doc is honest,
   but the headline could be misread in isolation.
2. The fallback trigger is described as read-back failure or
   concurrent removal; the doc does not name the implicit
   read-your-writes assumption for custom `Storage` backends (§2),
   under which `Ok(None)` without any race would also fall back.
3. The read-back error is discarded with no log (`_` at line 256);
   the doc says the call returns a default instead of failing, but
   does not say the error is silently swallowed — an observability
   regression risk if a backend starts failing reads after writes.
4. The pre-existing paragraph at lines 219-222 ("Each `enter` handler
   receives its own initialized value…") sits in the `get_or_default`
   doc and is imprecise for concurrent public callers after this
   change (they may now receive a competitor's latest value, as
   lines 212-213 disclose). Pre-existing wording, not introduced here.
5. The internal comment at lines 232-234 still says laziness allows
   "`enter` to return the same fresh value it stores", but `enter`
   no longer uses this helper (see §3). Stale comment, pre-existing
   and untouched by the commit.
6. Registry: `docs/audit/defects.md` was updated to
   "fixed (review pending)"; the mirror line in
   `docs/audit/defects.ru.md` (B5-D10) still says `open` — translation
   lag only.

### 6. Other checks

- Public signature unchanged (`dialogue.rs:225-230`): still
  `D: Default`, no `Clone` added, no other bound changes.
- Cost: one extra `get_dialogue` round-trip on the miss path only;
  negligible against the write it follows, and only on first
  initialization per chat in the normal case.
- `git show 83aa207d` confirms no other production hunks: the only
  code change is the read-back match in the `None` branch.

## Test runs

All cargo invocations with `TMPDIR=$PWD/target/tmp`, in
`/home/chechulin/Projects/teloxide-audit-wt`. The known pre-existing
`polling_prefetch_offset` breakage under `--all-features` was not
touched and does not affect these targets.

| Command | Result |
| --- | --- |
| `cargo test -p teloxide --test dialogue get_or_default_returns_the_stored_default_on_a_miss -- --exact` (baseline) | PASS (1 passed) |
| mutant: read-back replaced by `Ok(finish_return())`, same single test | **FAIL as required** (`2` vs stored `1` at `tests/dialogue.rs:482`); file restored byte-identical (sha256 above) |
| `cargo test -p teloxide --test dialogue` | PASS — 8/8, incl. `get_or_default_returns_the_stored_default_on_a_miss`, `get_or_default_does_not_construct_default_when_dialogue_exists` (`MustNotDefault`), `get_or_default_propagates_write_errors`, all `enter_*` tests |
| `cargo test -p teloxide --test dialogue_atomic --test dialogue_contract_model` | PASS — `dialogue_atomic` 0 tests without the feature (`#![cfg(feature = "atomic-dialogue-storage")]`), `dialogue_contract_model` 1 passed |
| `cargo test -p teloxide --features atomic-dialogue-storage --test dialogue_atomic --test dialogue_contract_model` (extra, to actually exercise the gated suite) | PASS — `dialogue_atomic` 3/3, `dialogue_contract_model` 2/2 |
| `cargo clippy -p teloxide --lib --all-features -- -D warnings` | PASS (clean) |
| `cargo clippy -p teloxide --test dialogue --all-features -- -D warnings` | PASS (clean) |
| `cargo clippy -p teloxide --test dialogue -- -D warnings` (extra, no features) | PASS (clean) |
| `cargo test -p teloxide --lib dialogue` (extra) | PASS — 19/19 `dispatching::dialogue` unit tests, incl. `fresh_policy` and all `enter_stage_tests` |

Final state check: sha256 of both reviewed files unchanged from the
commit; no reviewer edits remain (`git diff` empty for both files).
The only file added by this review is this report.
