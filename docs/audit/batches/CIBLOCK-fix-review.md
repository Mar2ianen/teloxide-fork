# CIBLOCK fix review — commits e37a98de, 04ecf3e0

Independent adversarial review of
`e37a98de4958cfd6710448316f332f6935432bbd` ("fix(multipart): B4-D13
follow-up — UnsupportedAttachmentSource keeps ErrorKind::Unsupported +
classification") and
`04ecf3e02bc7ba760cd5a7e7f311a060d2b365dc` ("fix(outbound): B3R-08
backlink consistency for refund successor owner"), on top of `0fc82c70`
(the CI-failing head; `1c03c681`, the check-examples fixture fix, is
explicitly out of scope here).

Context: GitHub CI on `0fc82c70` failed in "Emscripten on workerd" with
`AssertionError 'Expected unsupported attachment' 500 != 200` at
`experiments/cloudflare-tokio/src/bot_probe.rs:219-227`. The fixture
requires `bot.send_document(InputFile::file(..) | InputFile::read(..))`
on the Fetch transport to fail, before any network call, with
`Err(RequestError::Io(e))` where `e.kind() == ErrorKind::Unsupported`.
B4-D13 had reclassified that path to `Error::Custom` →
`io::ErrorKind::InvalidData`, breaking the kind check. `04ecf3e0`
closes the residual of the B3R-08 refund recompute (`a4e18d05`):
the recompute assigned a new reservation owner without setting the
job's `reservation_owner` back-pointer, so cancelling the successor
before the next grant pass stranded a phantom reservation.

Reviewed files verified byte-identical at the end of the review
(sha256, `git diff` empty over them; mutants below were applied with a
read-before-write script under `target/tmp/` and restored from the
captured original bytes):

- `crates/teloxide-core/src/serde_multipart/error.rs`
  sha256 `60be438c48e56dafb1e5d3c15e3fa5b930d7acabc68b5661b965139286dc459b`
- `crates/teloxide-core/src/types/input_file.rs`
  sha256 `a5dd3955c3b0099cb2dbf46026b64e0796b1d9fe4ea23546c49b89dd8a14f50b`
- `crates/teloxide-core/src/outbound/scheduler.rs`
  sha256 `a61f45f44b076995dfcb04a07ddb73e4525ab7ac0e865b399d385d4d64825fcb`

## Verdict

**accept-with-notes**

Both fixes are correct on every path reachable in their stated
scenarios. The multipart error chain from `send_document` to
`RequestError::Io(kind = Unsupported)` with
`is_multipart_serialization_error() == true` checks out transition by
transition against the code, the predicate's payload typing is exact,
and plain file-IO errors remain unclassified. The backlink assignment
in `recompute_ownerless_reservation_after_refund` makes
refund → successor → cancel release the hold for both `Job` and
`Lane` successors, and does not interfere when the successor is
granted instead. Both new tests are discriminating: the respective
mutants fail them (see Test runs).

The notes are hygiene/coverage qualifications, not blockers: the
backlink block is not gated on the `until` being `Some` (provably
harmless due to the `release_reservation` owner guard, but the
forward/back-pointer invariant is violated in that corner), the new
scheduler test covers only the `Job`/Global successor (the Lane path
is verified by inspection against the identical promote/grant
patterns), and the workerd runtime itself remains CI-only evidence —
locally NOT RUN, as the commit message states.

## Findings

### 1. Multipart (e37a98de): error path verified end to end

(a) *Fixture → `RequestError::Io(Unsupported)`*, step by step:

1. Fixture (`bot_probe.rs:219-227`): for
   `[InputFile::file("unused-fixture-file"), InputFile::read(&b"unpolled"[..])]`,
   `bot.send_document(file).chat_id(ChatId(42)).await` must be
   `Err(RequestError::Io(e))` with `e.kind() == Unsupported`, else the
   worker returns 500.
2. `Bot::send_document` (`bot/api.rs:110`, `local_macros.rs:579-586`)
   builds the `SendDocument` payload, declared multipart at
   `payloads/send_document.rs:11` (`@[multipart = document, thumbnail]`),
   so `.await` runs `MultipartRequest::Send`
   (`requests/multipart.rs:108-111`) → `Bot::execute_multipart`.
3. `execute_multipart` (`bot.rs:287-317`): on validation success,
   `serde_multipart::to_form(payload).map_err(RequestError::from)`
   (`bot.rs:300-301`) — the `From<Error>` conversion happens here,
   synchronously; the resulting `params` is propagated by `params?`
   (`bot.rs:307`) before `net::request_multipart` (`bot.rs:308`) is
   ever reached. So the fixture's "fail before Fetch" requirement
   holds by construction.
4. `to_form` (`serde_multipart/mod.rs:36-46`): serialize (recording
   `attach://` ids), `collect_attachments` over `move_files`
   (File/Read need attach, remote sources do not), correspondence
   check, then `finish_form`.
5. `finish_form` wasm branch (`serde_multipart/mod.rs:114-137`,
   cfg `wasm32` + `unknown|none|(emscripten, workers)`):
   `file.into_fetch_part()?` at line 132 propagates the error out of
   `finish_form`/`to_form` unchanged — no wrapping, no double
   conversion.
6. `into_fetch_part` (`types/input_file.rs:467-484`, identical cfg
   predicate): `Bytes` → part, `Url|FileId` → `None`,
   `File(_)|Read(_)` → `Err(Error::UnsupportedAttachmentSource)`
   (lines 481-483). Both fixture inputs land here.
7. `From<Error> for RequestError` (`serde_multipart/error.rs:73-95`):
   the dedicated arm (84-87) produces
   `RequestError::Io(Arc::new(io::Error::new(Unsupported, Error::UnsupportedAttachmentSource)))`.
   Arm order is safe: `Error::Io` (76) and the catch-all (89-92) do
   not match the unit variant.

The cfg predicate is textually identical in `finish_form`,
`append_attachments` (`mod.rs:149-171`), and `into_fetch_part` — no
target can take the wasm `finish_form` without the `into_fetch_part`
impl. The workerd CI job builds the probe with
`teloxide[workers]` (`experiments/cloudflare-tokio/Cargo.toml:13` →
`crates/teloxide/Cargo.toml:24` forwards `teloxide-core/workers`),
matching `all(target_os = "emscripten", feature = "workers")`
(`.github/workflows/experimental-cloudflare-tokio.yml:83-103`).

(b) *Predicate exactness* (`error.rs:60-71`):
`is_multipart_serialization_error()` checks
`error.get_ref().is_some_and(|s| s.is::<Error>())` on the `RequestError::Io`
payload. `io::Error::new(kind, Error::UnsupportedAttachmentSource)`
boxes the concrete `serde_multipart::error::Error` as payload, so
`get_ref()` yields `Some(&Error)` and `is::<Error>()` is true — the
payload is exactly the multipart error type, not a string/Kustom
stand-in. Conversely the pre-existing arm `Error::Io(ioerr) →
RequestError::Io(Arc::new(ioerr))` (line 76) passes plain file IO
through unchanged; the distinguished test
`serialization_errors_are_distinguished_from_file_io` (lines 101-110)
still asserts `!is_multipart_serialization_error()` for
`Error::Io(io::Error::other("read failed"))` and passes. The only
constructions of an `io::Error` wrapping `Error` are the two `From`
arms (84-92), both intentionally multipart-classified; native
`into_part` file errors surface as body streams, not via this path.

(c) *derive_more, Display, dead_code*: `#[derive(Debug, derive_more::From)]`
(`error.rs:7`) generates `From<T>` only for single-field variants;
the new unit variant generates nothing, and those impls target
`From<X> for Error`, a different impl from the manual
`From<Error> for RequestError` — no coherence/ambiguity conflict
(compilation + clippy confirm). `Display` (lines 46-49) has an
explicit arm in the exhaustive match — the compiler enforces
completeness for future variants. The enum is `pub(crate)`, so the
new variant is not a public-API addition; the only public-surface
change is the intended kind restoration (`InvalidData` →
`Unsupported`) on the wasm Fetch unsupported-attachment path.

`#[allow(dead_code)]` (line 22) is empirically necessary: removing it
makes native `cargo check -p teloxide-core --lib` warn "variant
`UnsupportedAttachmentSource` is never constructed". Construction
sites are exactly: the wasm-cfg `into_fetch_part`
(`input_file.rs:482`), the `From` payload echo (`error.rs:86`), and
the unit test (`error.rs:118`) — the doc comment's "wasm Fetch path
(and in tests)" omits the payload echo; harmless imprecision (note
N3). The circularity (variant only constructed by code that matches
on it) is why rustc's dead-code reachability still fires natively.

(d) *Mutant*: `Unsupported` → `InvalidData` in the special arm makes
`unsupported_attachment_source_keeps_kind_and_classification` fail
with `left: InvalidData, right: Unsupported` (`error.rs:121`).
Restored byte-identical (sha256 above).

### 2. Backlink (04ecf3e0): refund → successor → cancel verified

(a) *Cancel path.* `recompute_ownerless_reservation_after_refund`
(`scheduler.rs:1341-1411`): owner gone (`None`/dead) → dead parked
fronts dropped → `head_ref = queue.front()` → `until` recomputed →
`reservation.owner = Some(head_ref)` (1388-1391) → new block
(1397-1410) sets `reservation_owner = Some(window)` on the successor
job. `remove_waiting` (933-959) reads that back-pointer (950) and
calls `release_reservation(window, owner)` with
`owner = Lane(lane)` if the job is in a lane, else `Job(job)`
(951-954); the guard in `release_reservation` (903) requires
`reservations[window].owner == Some(owner)`.

- *Job successor* (the new test's Global case): `head_ref =
  CandidateRef::Job(c)`, backlink on `c`, cancel builds
  `CandidateRef::Job(c)` — guard passes, reservation removed, parked
  queue woken. The test asserts exactly this
  (`refund_successor_owner_backlink_releases_on_cancel`: owner and
  `until == t0` after the NoRequest refund, reservation gone after
  `cancel(c)`).
- *Lane successor*: queue references for lane jobs are always
  `CandidateRef::Lane` — `reference_of` (1979-1985) maps any lane job
  to `Lane(lane)`, and the grant-pass assignment (`scheduler.rs:1800-1805`)
  stores that reference as owner and sets the backlink on
  `candidate.job` (the lane head). The new block resolves
  `CandidateRef::Lane(lane)` to the first live pending job with the
  identical `find_map(|&(_, job)| jobs.contains_key(&job)…)` pattern
  used by `promote_reservations` (1551-1556), and `remove_waiting`
  rebuilds `CandidateRef::Lane(lane)` from `job.meta.lane`. Backlink
  target, owner reference, and cancel-rebuilt reference all denote
  the same lane head. ✓ (Verified by inspection; see note N2.)

(b) *Granted instead of cancelled.* `grant()` removes the job from
`self.jobs` (`scheduler.rs:2107`) — the `Job` struct, backlink
included, is dropped and never read afterwards.
`rearm_reservations` (1599-1629, invoked right after grant at
1785-1790) only recomputes `reservation.until` from the new queue
front's weight; it neither reads nor writes owner/backlink.
`reservation_owner == Some(successor)` becomes a dead-owner entry
that `promote_reservations` drops at the next pass (1531-1547:
queue drained → entry removed) — pre-existing lifecycle, unaffected
by the backlink, which died with the granted job. If the promoted
successor is re-evaluated and blocked again, the grant-pass
assignment (1803-1805) rewrites the same backlink value
idempotently. No interference. ✓

(c) *Mutant*: neutering the assignment
(`job.reservation_owner = job.reservation_owner.clone()`) makes the
new test fail at the reservation-release assertion
(`scheduler.rs:6986`: "cancelled successor must release the
reservation via its back-pointer"). Restored byte-identical
(sha256 above).

### 3. Notes (non-blocking)

- **N1 — backlink not gated on `until.is_some()`** (`scheduler.rs:1388-1410`).
  The owner assignment sits under
  `if let (Some(until), Some(reservation))`, but the new backlink
  block runs unconditionally after it. If `earliest_for` returns
  `None` (window-set semantics, `scheduler/window.rs:93-105,210-215`:
  head weight exceeds some window's capacity, so it never fits), the
  forward owner is *not* updated while the back-pointer *is* set —
  the pair diverges. Observable impact is nil-to-date: cancellation
  then calls `release_reservation`, whose guard (`owner ==
  Some(rebuilt_ref)`, 903) fails against the stale/`None` owner and
  no-ops — identical to pre-fix behaviour — and
  `release_previous_reservation_if_changed` clears the stale
  backlink when the job is re-evaluated (1724-1728). The branch is
  also likely unreachable for heads that reached a reservation queue
  via a `reserve: Some(window)` verdict. Still, gating the backlink
  block on the same condition would restore the invariant
  "backlink set ⇒ forward owner set" for free; recommended as
  follow-up hygiene.
- **N2 — Lane successor path untested.** The new test pins only the
  `Job`/Global successor. The Lane resolution is code-identical to
  `promote_reservations` and mirrors the grant pass, and the
  owner-reference identity argument in Finding 2(a) is complete —
  but a lane-head variant of the reproducer would pin it against
  future refactors. (Pre-existing residual, not introduced here: the
  backlink lives on the *current* lane-head job; if that head is
  granted and the next head is cancelled before any grant pass or
  recompute sets its backlink, `remove_waiting` finds
  `reservation_owner == None` and the `Lane` reservation relies on
  promotion expiry. The grant pass has the same shape.)
- **N3 — variant doc imprecision** (`error.rs:15-21`): "Constructed
  only on the wasm Fetch path (and in tests)" omits the `From`-arm
  payload construction (`error.rs:86`), which is also why the
  `dead_code` allow is load-bearing natively (verified empirically,
  Finding 1(c)). Documentation-only.
- **N4 — workerd runtime NOT RUN locally.** Local evidence is the
  unit pin (kind + classification + message), the distinguished-Io
  regression test, and the cfg-identical code trace above. The
  Emscripten-on-workerd fixture run is the remaining verification
  and is tracked by CI (commit message states this honestly).
  Emscripten *without* the `workers` feature falls through to the
  native `append_attachments`/`into_part` path — pre-existing cfg
  design, unchanged by this commit; the probe enables `workers`.

## Test runs

All cargo invocations with `TMPDIR=$PWD/target/tmp` (per machine
`/tmp` quota), in `/home/chechulin/Projects/teloxide-audit-wt` at
HEAD `04ecf3e0`.

| Run | Outcome |
| --- | --- |
| `cargo test -p teloxide-core --lib serde_multipart` | PASS — 36 passed, 0 failed |
| `cargo test -p teloxide-core --lib outbound::scheduler` | PASS — 128 passed, 0 failed, 2 ignored |
| Mutant A (`Unsupported`→`InvalidData`, `error.rs:85`): `unsupported_attachment_source_keeps_kind_and_classification` | FAIL as expected (exit 101; `left: InvalidData, right: Unsupported`); restored, sha256 `60be438c…459b` match, `git diff` clean |
| Mutant B (backlink assignment neutered, `scheduler.rs:1408`): `refund_successor_owner_backlink_releases_on_cancel` | FAIL as expected (exit 101; reservation-release assertion, `scheduler.rs:6986`); restored, sha256 `a61f45f4…5fcb` match, `git diff` clean |
| `#[allow(dead_code)]` removal probe: `cargo check -p teloxide-core --lib` | 1 warning "variant `UnsupportedAttachmentSource` is never constructed" (allow is necessary natively); restored |
| `cargo clippy -p teloxide-core --lib -- -D warnings` (restored tree) | PASS (exit 0) |
| Post-restore targeted re-run (both new tests + `serialization_errors_are_distinguished_from_file_io`) | PASS — 3 passed |
| Workerd runtime fixture (Emscripten on workerd) | NOT RUN locally (no workerd); CI re-run is the verification (N4) |

Final tree state: `git diff` clean over all reviewed files; only
pre-existing untracked `scripts/audit_inventory.py` (not from this
review) and this file. Mutant scratch under `target/tmp/` removed.
