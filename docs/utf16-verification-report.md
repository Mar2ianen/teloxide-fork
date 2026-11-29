# UTF-16 verification report

Snapshot: 2026-11-29, branch `test/lean-utf16-entities`. The repository
`HEAD` is `9fa5bba7924830ff7537a1b619871e4048f69faa`, matching
`origin/test/lean-utf16-entities`; its base is `origin/next` at
`b7bbee0b40f23767ef5ed61891d77b0f97f03009`. The changes described here are
the uncommitted working-tree delta on that commit. PR
[#76](https://github.com/Mar2ianen/teloxide-fork/pull/76) is open, draft, and
targets `next`. No merge or phase-C work is included.

## Findings closed

| Finding | Result | Evidence and limit |
| --- | --- | --- |
| Theorem axioms were not exhaustively allowlisted | Closed | Kernel-reported audit of 34 public UTF-16 theorems and four transitively used private helpers; only the reviewed standard axioms remain. |
| Range translation lacked a formal bridge | Closed | `byteRange_val_eq_checkedRangeOption` connects the extracted `Usize` range result to the mathematical `CheckedRange`; the extracted production range helper has a proved refinement obligation. |
| Fuzz splitting truncated text lengths | Closed | UTF-16 target uses a 16-bit split selector and has a fixed valid long-Unicode case; invalid transport bytes are not described as valid Rust `str`. |
| Differential failures were not shrinkable/replayable | Closed | Bounded batch/timeout handling, JSON mismatch records, deterministic shrink pass, and replay path were exercised with an intentionally incorrect test oracle. |
| Unicode coverage was mostly hand-picked | Closed | Pinned Unicode 17.0.0 / Emoji 17.0 inputs, reproducible generator, scalar-space exhaustive test, metamorphic properties and differential corpus. |
| Parser timing omitted workload and allocation evidence | Closed | 24 workloads, 15 process runs, alternating paired samples, separate allocation executable, raw CSV and host/source metadata. A 1-byte workload is statistically neutral/slightly slower; it is reported rather than hidden. |
| Lean verification sources entered the package | Closed | `lean/**` is excluded from `teloxide-core`; package-list and built archive preflight passed. |

## Formal result and trust boundary

The verification workspace pins lean-rust/Aeneas to
`github:conao3/lean-leanfran/f916ea9e7e1747281e161255562f1ae8c29601a5?dir=Rust`.
The run used `cargo-lean-rust 0.5.0` and Nix-provided `rustc 1.99.0`; the
standalone Lean oracle is built with the pinned Lake project. The extraction
reported two production functions and two obligations:

```text
extracted 2 functions, 2 obligations
PASS: 2 expected UTF-16 models and 2 proved obligations match expected-obligations.toml
PASS: verification/utf16/src/utf16_offset.rs is the exact production-source symlink
PASS: kernel-reported axioms match the allowlist for 34 public UTF-16 theorems; 4 private proof helpers are transitively covered
PASS: generated External.lean axioms are declared, but none occur in an audited theorem's kernel dependency set
```

The extracted production helpers are `byte_offset_in` and `byte_range_in`.
Both refinement obligations are `proved` and report exactly
`Classical.choice`, `Quot.sound`, and `propext`. The independent theorem
allowlist is `verification/utf16/expected-lean-axioms.toml`; the audit commands
are in `crates/teloxide-core/lean/Proofs/AxiomAudit.lean`. The generated
external declarations `core.result.Result.ok` and
`core.slice.Slice.binary_search_by_key` are documented but do not occur in any
audited theorem's kernel dependency set.

The mathematical bridge specifies exact UTF-16-coordinate lookup, absence for
non-boundaries, checked addition, non-empty ranges, and lookup of both
endpoints. `RepresentsTextBoundaries` explicitly connects an Aeneas table to
the scalar-prefix graph. It is a predicate, not a proof that Rust constructs
that table.

The full extraction/check/strict-build/theorem-audit command sequence passed
on this worktree. The negative gate also passed every expected rejection and
restored its source/lock inputs:

| Scenario | Observed result |
| --- | --- |
| Baseline extraction check, obligation manifest, source link, strict build, axiom audit | All passed |
| Independent mathematical theorem changed to `sorry` | Rejected by axiom audit |
| Stale lock; unexpected model; unexpected obligation; stale source link | Each rejected by its designated gate |
| Missing range proof | Check recorded missing; manifest and strict build rejected it |
| Transitive injected axiom | Check recorded it; manifest and strict build rejected it |
| Production lookup mutation | Rejected as stale extraction input |
| Broken termination measure | Lake build and strict build rejected it |
| Range proof changed to `sorry` | Check recorded it; manifest and strict build rejected it |
| Restored final sources | Check, manifest, source link, strict build, axiom audit all passed |

The captured negative-gate summary is at
`target/utf16-formal-gate/reports/formal-gate-negative-tests.txt` (build-local,
not a tracked artifact). The reproducible gate is
`scripts/check_utf16_formal_gate.sh`.

Evidence classification:

- **PROVED-PRODUCTION:** Aeneas extracted the checked-in production helper via
  the verified source symlink. The lookup and checked-range helper refinements
  are proved for strictly increasing `Usize` boundary tables.
- **PROVED-MODEL:** the Lean model proves prefix-coordinate monotonicity,
  uniqueness, lookup soundness and completeness, table ordering, the
  `RepresentsTextBoundaries` bridge, and exact `CheckedRange` classifications.
- **DIFFERENTIAL:** the compiled Lean oracle agreed with Rust on the pinned
  Unicode corpus and generated batches described below.
- **PROPERTY/FUZZ:** Rust properties, exhaustive scalar-space checks and
  libFuzzer exercise concrete map construction and parser behavior.
- **ASSUMED:** the extracted lookup precondition is strict ordering; concrete
  text refinement additionally assumes the explicit table-representation
  equality.
- **UNVERIFIED:** Aeneas does not prove that `str::chars`,
  `char::len_utf8`, and `char::len_utf16` construct the represented table.
  Parser composition and those standard-library calls remain tested rather
  than formally refined. No 32-bit target was installed in this environment.

The TCB includes rustc/standard-library behavior, Charon/Aeneas translation,
Lean's kernel, the proof/model definitions, the extraction symlink and lock,
the JSON oracle adapter, and the independent Rust test oracle. This work does
not prove Telegram server parsing or malformed-surrogate JSON behavior.

## Unicode corpus and tests

The checked-in generator consumes immutable Unicode Character Database
17.0.0 and Emoji 17.0 URLs and SHA-256 hashes recorded in
`verification/utf16/unicode/17.0.0/sources.toml`. `SOURCES.md` records
provenance, license and the fact that UAX test vectors are used as scalar
sequences, not as a claim that Teloxide implements those UAX algorithms.
Generation is reproducible with:

```sh
python3 scripts/generate_utf16_unicode_cases.py --check
python3 scripts/generate_utf16_fuzz_seeds.py --check
```

The generator verified every source hash and reproduced:

- 5,968 unique Unicode source sequences in the 198,310-byte TSV fixture
  (SHA-256 `be65e4cc61317f0ebe8dc4a9b46adf73892795d4952dbbca910a3b95beda7b9b`);
- 31 fixed semantic sequences in the separate 4,070-byte JSON fixture,
  including Arabic/Hebrew marks, Indic scripts, CJK extensions, Hangul/Jamo,
  normalization variants, combining stacks, bidi controls, ZWJ, flags,
  keycaps, emoji tags, private-use, noncharacters, controls and CR/LF; and
- representatives from 174 Script properties, 99 Script_Extensions names and
  all 30 general categories, plus 766 grapheme vectors, 1,280 selected
  normalization vectors, 512 bidi vectors, and 764 emoji vectors.

Unassigned scalars are included; surrogate code points are excluded. The Rust
fixture/property tests passed: **27 passed, 0 failed, 1 ignored** in the UTF-16
unit-test module. The deep parser property used 10,000 generated cases and
passed. The exhaustive test visited all **1,112,064** Unicode scalars in
512-scalar chunks, including **1,048,576** supplementary scalars. It checked
UTF-8/UTF-16 lengths, each scalar-start boundary and range, surrogate-interior
rejection, end/out-of-bounds offsets and full chunk ranges; it passed in 0.28 s.

The Lean differential ran with all three fixed seeds:

```text
0x55544631365f4c4e
0x0123456789abcdef
0xfeedfacecafebeef
```

Each seed used the 10,000-case deep profile in addition to the pinned corpus,
guaranteed-valid batches, malformed range positions and surrogate splits. The
Lean differential passed in 94.60 s on the final harness. The subprocess protocol bounds each
batch (2,048 cases / 8 MiB), each request (1 MiB), output (64 MiB), and
execution time (60 s).

The failure path was tested separately with a deliberately incorrect fake
oracle: it emitted a JSON mismatch, shrank it in seven bounded oracle checks,
and wrote original/minimized requests plus expected/actual results. Replaying
that generated JSON against the real Lean oracle passed. This was a harness
test, not a production mismatch.

## Fuzz corpus and minimization

The tracked `fuzz/corpus/message_entity_utf16` contains 274 files / 84,665
logical bytes (about 1.1 MiB allocated on disk). `cargo fuzz cmin`, run on a
disposable copy, produced 203 files / 67,794 logical bytes (about 812 KiB
allocated) and retained the corpus's 696 instrumented coverage edges. The
fixed semantic directory contains 31 generator-managed Unicode inputs
(2,777 bytes) plus one additional hash-named seed; all 32 files total 3,984
logical bytes. The cmin operation did not include or modify this separate
seed directory.

A 5-second fuzz run over the minimized corpus plus the seed directory loaded
235 files / 71,778 bytes, completed 40,976 executions with no crash, and
reported 687 coverage counters / 3,650 features. It used
`-max_len=16384`. The result describes this bounded local run, not a proof or a
long-duration fuzz campaign.

## Mutation testing

Recorded focused `cargo-mutants` results:

| Target | Generated mutants | Caught | Unviable | Missed | Timeouts |
| --- | ---: | ---: | ---: | ---: | ---: |
| `message_entity.rs` parser/range behavior | 52 | 20 | 32 | 0 | 0 |
| `utf16_offset.rs` production lookup/range helpers | 26 | 26 | 0 | 0 | 0 |

Unviable mutants are not counted as caught. The helper target uses
`types::utf16_offset_tests::helpers_match_sorted_table_contract`, including a
child-process guard so a non-progressing binary-search mutant is terminated.
Mutation artifacts and per-mutant logs are build-local under `target/`.

## Parser benchmark and package preflight

The end-to-end benchmark compares the production parser with the implementation
at legacy base SHA `b7bbee0b40f23767ef5ed61891d77b0f97f03009`. It verifies full
mapped ranges, text, order and kind payloads before timing. Each of 24
workloads ran 15 separate processes, with nine 50,000-parse paired samples per
process, warm-up and alternating current/legacy order. CPU affinity was pinned
to CPU 2. Timing used `System`; allocation counting used a separate
`GlobalAlloc` executable. Results are host-local microbenchmarks, not an
application-latency claim.

Representative values (nanoseconds per parse; ratio is the median of paired
sample ratios):

| Workload | Current | Legacy | Ratio | Current-faster processes |
| --- | ---: | ---: | ---: | ---: |
| Empty text / zero entities | 6.63 | 26.84 | 0.248 | 15/15 |
| 1 UTF-8 byte / 1 entity | 58.72 | 57.44 | 1.012 | 4/15 |
| 2 UTF-8 bytes / 1 entity | 58.31 | 58.39 | 0.989 | 10/15 |
| 63 UTF-8 bytes / 1 entity | 185.95 | 430.03 | 0.439 | 15/15 |
| 64 UTF-8 bytes, 4-byte emoji / 1 entity | 216.55 | 431.17 | 0.511 | 15/15 |
| 65 UTF-8 bytes, 4-byte emoji / 1 entity | 199.66 | 455.39 | 0.448 | 15/15 |
| 2,048 emoji scalars / 32 sparse entities | 9,397.58 | 10,919.47 | 0.876 | 15/15 |
| 2,048 scalars / 256 dense entities | 14,595.50 | 23,076.28 | 0.631 | 15/15 |
| 2,048 scalars / 128 mixed valid-invalid | 8,616.38 | 13,673.40 | 0.631 | 15/15 |

The 1-byte difference is about 1.3 ns; its paired 5th–95th percentile ratio
was 0.857–1.107, so the measurement does not establish a meaningful
regression. The 2-byte case is similarly neutral. All remaining workloads had
a median paired ratio below 1; some long sparse workloads had individual
paired ratios above 1, and the raw distribution is retained rather than
presented as a universal speedup.

Allocation counts are from a separate executable and do not perturb timing.
Examples (`allocations, requested bytes`, current vs legacy): empty `0/0` vs
`1/64`; 63-byte input `2/1,184` vs `6/2,144`; 2,048-byte sparse ASCII
`5/35,184` vs `15/133,408`; 256-entity dense input `8/53,104` vs
`18/151,328`; 64 invalid entities `1/32,784` vs `11/131,008`.

Raw per-process CSV, combined paired samples, summary, allocation CSV and
metadata are checked in at
[`benchmarks/utf16-entity-parse/2026-11-29-ab-final`](benchmarks/utf16-entity-parse/2026-11-29-ab-final).
There are 15 raw CSVs and 3,240 paired samples. Metadata records
`rustc 1.100.1`, `cargo 1.100.1`, AMD Ryzen AI 9 H 365, benchmark binary
hashes, source hashes and the pinned baseline. It records
`worktree_dirty=true`; measurements cover the then-current worktree, not only
the HEAD commit.

`scripts/check_utf16_package_preflight.sh` passed. Cargo listed 519 package
files; the verified `.crate` archive was 745,114 bytes compressed and 5,094,182
bytes unpacked. Lean/Aeneas/UCD verification sources were excluded while the
production lookup, benches and test fixtures remained packaged. Cargo emitted
the existing warning that locked `chacha20 0.10.1` is yanked; dependencies
were not changed as part of this work.

## Remaining gates and limitations

The local formal, axiom, negative-gate, package, Unicode, deep differential,
replay/shrinker, cmin and bounded fuzz checks listed above passed. Final local
gates on the completed diff also passed:

| Gate | Result |
| --- | --- |
| `cargo +nightly-2025-06-12 fmt --all -- --check` | Passed |
| `actionlint .github/workflows/*.yml` | Passed (v1.7.12) |
| Codegen tests with `full nightly` | 10 passed |
| Clippy, workspace/all targets/all features, warnings denied | Passed |
| Workspace lib/bin tests | 548 passed, 3 ignored; macros 8 passed |
| Workspace integration tests, all features | Passed; external Redis/Postgres service tests ignored locally; SQLite tests passed |
| Workspace tests and doctests with `full nightly` | Passed; 36 teloxide doctests and 30 teloxide-core doctests passed |
| Workspace examples; no-default-features checks | Passed |
| MSRV check with Rust 1.85.0, workspace/all targets/full | Passed |
| Exhaustive scalar-space test | 1,112,064 scalars, passed |
| Three-seed deep Lean differential | Passed in 94.60 s |
| Package preflight | Passed; 519 files |
| Rustdoc generation | Passed with existing unresolved `SqliteStorage`/`RedisStorage` intra-doc-link warnings outside the changed files |
| Clean checkout | Extraction, obligation manifest, source symlink, strict proved build and kernel axiom audit passed; checkout stayed clean |
| Clean-checkout negative formal gate | All expected rejection scenarios passed; source and lock inputs restored; checkout stayed clean |

The full `cargo test --workspace --test '*'` command without storage features
does not run because Cargo selects test targets that require those features;
the all-features integration run above is the successful corresponding gate.
CI has not been used as a substitute for local checks. No conclusion here
covers Markdown/HTML semantics or phase C.
