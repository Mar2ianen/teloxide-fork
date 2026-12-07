# telegram-entity-proptest

Test-only generator for Telegram Bot API formatting entities, as a first step
toward #149. Uses the existing public `teloxide-core` types and Proptest 1.11.0
(the version in the main workspace lockfile). It is an isolated workspace,
not a new published crate or a dependency of any production crate.

## Use

```rust
use proptest::prelude::*;
use telegram_entity_proptest::formatted_text;

proptest! {
    #[test]
    fn render_roundtrip(case in formatted_text()) {
        // Pass case.text and case.entities to the renderer and compare the
        // independently parsed semantic output with this original fixture.
        prop_assert!(!case.text.is_empty());
    }
}
```

From the repository root:

```sh
cargo +1.85.1 test --locked --manifest-path fuzz/entity-proptest/Cargo.toml
cargo +nightly-2025-06-12 fmt --manifest-path fuzz/entity-proptest/Cargo.toml -- --check
```

The standalone lockfile is checked in and uses dependency versions compatible
with Rust 1.85, including the main workspace's `psm` 0.1.27. The main
workspace lockfile and existing CI gates are untouched. The framework
dependency is enabled only with the opt-in `tdlib-oracle` test feature.

## TDLib differential

The dedicated workflow checks this isolated crate on Rust 1.85.1, then builds
only the local parser probe from [pinned TDLib](https://github.com/tdlib/td/tree/f10611ee1f03f91ddae8185483a1ccfd3d664668)
and runs the bounded differential. It does not use a bot token, make Telegram
requests or add TDLib to production dependencies. On Linux, with `g++`,
CMake, Ninja, gperf, OpenSSL and zlib development headers:

```sh
CXX=g++ bash fuzz/entity-proptest/tdlib-oracle/build.sh /path/to/pinned-tdlib /tmp/tdlib-oracle
TDLIB_MARKDOWN_ORACLE=/tmp/tdlib-oracle/render-oracle \
  cargo +1.85.1 test --locked --manifest-path fuzz/entity-proptest/Cargo.toml \
    --features tdlib-oracle -- --nocapture
```

The oracle independently parses renderer output. We compare visible text
exactly and compare entity records by kind, UTF-16 offset, UTF-16 length and
supported semantic payload. Entity order alone is normalized by sorting the
records; records are not dropped, ranges are not recomputed to match the
renderer, and changed text is not trimmed or Unicode-normalized.

CI has two distinct sources of evidence:

- **Upstream parser fixtures:** run the unmodified MarkdownV2 test section of
  [pinned `test/message_entities.cpp`](https://github.com/tdlib/td/blob/f10611ee1f03f91ddae8185483a1ccfd3d664668/test/message_entities.cpp#L1454-L1677)
  against the pinned parser objects. Its 253 cases cover accepted and rejected
  input, escape rules, links, fences, quotes and UTF-16 results. The source is
  checksum-checked and consumed from the fetched, Boost-licensed TDLib tree;
  the fixtures are not copied into this repository.
- **Renderer differential:** 1,024 seeded MarkdownV2 cases cover bold,
  strikethrough, spoiler, inline code and links, including shuffled adjacent
  spans, strictly nested styles/links, astral coordinates and escaped URL
  payloads. The 128 HTML cases and exact multiline controls remain, plus a
  separate HTML fenced-code check. These tests run Teloxide's actual Renderer
  and assert exact visible text and semantic records.

The broader structural generator, including synthetic `TextMention` users, is
tested separately. MarkdownV2 italic/underline still produces
[visible carriage returns](https://github.com/Mar2ianen/teloxide-fork/issues/157).
[Fenced Pre currently adds a trailing visible newline](https://github.com/Mar2ianen/teloxide-fork/issues/158) in MarkdownV2; the
upstream fixtures still test input grammar for these forms, but they are not
a passing Teloxide round-trip claim. No generated case is dropped after
parsing. A generic Markdown-to-MarkdownV2 converter or CommonMark suite is not
a substitute for this oracle and Telegram-specific corpus.

To run just the upstream fixtures after building the oracle:

```sh
CXX=g++ bash fuzz/entity-proptest/tdlib-oracle/upstream-markdown.sh \
  /path/to/pinned-tdlib /tmp/tdlib-oracle
```

### Longer local runs

The differential tests reuse a bounded native oracle worker instead of starting
TDLib once per sample. Each request and reply is length-prefixed; syntax errors
are per-case results, while broken pipes, transport errors or the worker deadline
fail the test. The Linux probe uses GNU `timeout` and restarts the worker after
4,096 requests or five seconds, whichever comes first. CI keeps the same
fixed seeds and budgets. To explore the
supported MarkdownV2 grammar with a larger reproducible sample:

```sh
TDLIB_ORACLE_CASES=100000 TDLIB_ORACLE_SEED=156159 \
  TDLIB_MARKDOWN_ORACLE=/tmp/tdlib-oracle/render-oracle \
  cargo test --manifest-path fuzz/entity-proptest/Cargo.toml --locked \
  --features tdlib-oracle --test tdlib_roundtrip tdlib_renderer_roundtrip_markdown -- --nocapture
```

This checks generated cases in the current supported domain and stops after
shrinking the first semantic failure. It is not a scanner of all Bot API markup
and does not change the open issues listed below.

## Domain

Based on the [Bot API nesting rules](https://core.telegram.org/bots/api#formatting-options):

- Nonempty spans with scalar-aligned UTF-16 offsets; offsets are computed from
  the generated text, not from teloxide's range mapper.
- A bounded tree of five styles, links, synthetic user mentions, custom emoji
  and date/time leaves.
  Distinct styles can have identical boundaries or be nested over subranges.
- Code and pre are isolated blocks; quotes are top-level and contain only plain
  text and styles. No crossings, nested quotes, nested same-kind styles or
  overlapping code/pre.
- Unicode fragments include astral emoji, combining marks, ZWJ sequences and
  Markdown/HTML metacharacters.
- Shrinking operates on the tree and recomputes every range. No rejection
  sampling or independently shrinking integer offsets.

This is a conservative structural grammar, **not an authoritative validator**
or a complete generator of all Telegram entities. It does not claim that a
particular TDLib version, account or bot can send every generated payload.
Detected/passthrough entities, adjacent same-kind entities,
arbitrary input ordering, malformed shapes and richer quote combinations are
not covered yet. Custom emoji uses a fixed synthetic test fixture from the
public Telegram formatting example; date/time support must be checked against
the pinned oracle. Parser normalization (including trimming and merging) must
be explicitly specified before comparing round trips.

## What remains

The structural generator and the smaller, exercised TDLib round-trip domain
are not interchangeable claims. The broader grammar needs separate coverage
for entity normalization and renderer issues #141, #142, #147 and #148 as
their fixes land. Do not ignore unexpected parser output, merge spans by
default, or treat a green structural-only test as a passing round-trip.


## Extended conformance prototype (#174–#178)

This draft is stacked on the tested #156 worker/grammar revision
`50ee31586c1fc3c735d07473cc4995f1f1301d88`. It does not modify
production crates or the main lockfile. Retarget to next after #156 is
integrated; do not merge this draft without independent compilation and tests.

Reference revisions:

- TDLib: f10611ee1f03f91ddae8185483a1ccfd3d664668
- Telegram Bot API Server 10.5: 5df614c91dab8662cfbb24a501ec89949fdcfebb
  (its td gitlink equals the pinned TDLib revision)
- TelegramMessenger/mtproto-engine: f2807beb89bc0d33dd4613a1d6297fa1096f7362

### Implemented lanes (initial source, not a completed campaign)

| Lane | Current executable test source | Remaining scope |
|---|---|---|
| #175 | Checked UTF-16 offsets/ranges versus TDLib substring/length; strict Rust-only rejection; release microbenchmark | measured runs, allocation counters, historical release baseline |
| #176 | ChatId valid shared ranges, UserId URL parsed by LinkManager | message/thread links, sentinel/future-domain disposition |
| #177 | date URL and actual Renderer date/emoji output parsed by TDLib | Markdown custom emoji after #154, TextMention, rich-text frontend, broader format grammar |
| #178 | actual pinned TBA Client.cpp command and entity conversion bodies | keyboard, permissions, media, multipart, full actor-dependent paths |
| Transport | real pinned NetSim sidecar; actual teloxide Bot against a synthetic loopback HTTP fixture | seeded impairment profiles, repeated measurements, server-side delivery accounting, dispatcher cancellation |

The existing framed worker is shared by the parser, primitives and TBA lanes.
C++ status 0 is success, 1 is upstream rejection, 2 is infrastructure error.
Only compare UTF-16 valid scalar boundaries with TDLib: its substring helpers
are not checked range validators. Rust strict and lossy policies are tested
separately. Date flags are observed via TDLib FormattedDate equality, not
inferred from rendered strings. Compare valid domains, not arbitrary future
IDs or secret-chat IDs. Known differences stay individually documented.

Build the existing TDLib driver with the original two arguments, then run:

```sh
export TDLIB_MARKDOWN_ORACLE=/absolute/path/to/build/render-oracle
cargo +1.85.1 test --locked --manifest-path fuzz/entity-proptest/Cargo.toml \
    --features tdlib-oracle --test tdlib_primitives -- --nocapture
cargo +1.85.1 test --locked --release --manifest-path fuzz/entity-proptest/Cargo.toml \
    --features tdlib-oracle --test tdlib_primitives utf16_benchmark \
    -- --ignored --nocapture --test-threads=1
```

The benchmark reports identical checked output checksums and total nanoseconds
for 32 repetitions over 4 alphabets × 4 lengths × 4 query counts. TDLib time
is recorded inside the C++ process, excluding IPC and validation. Rust
separates map-build-plus-query from prebuilt lookups. Initial build uses the
existing oracle's C++ -O1 driver and CMake Release tdutils; Rust uses release.
For meaningful comparison record optimization flags, CPU, compiler versions,
warm-up/repeated samples and noise, and measure allocation counts separately.
No performance claims until those experiments run.

For TBA, download/checkout the exact server revision separately and supply
its source directory as the optional third build argument:

```sh
bash fuzz/entity-proptest/tdlib-oracle/build.sh "$TDLIB_SRC" "$BUILD" "$TBA_SRC"
export TDLIB_MARKDOWN_ORACLE="$BUILD/render-oracle"
cargo +1.85.1 test --locked --manifest-path fuzz/entity-proptest/Cargo.toml \
    --features tba-oracle --test tba_wire -- --nocapture
```

The extraction script checks the exact Client.cpp git blob ID, then includes
four unchanged method bodies in a minimal test translation unit. It compiles
against the actual generated TDLib API types. This tests that narrow conversion
stage, not complete server acceptance, storage or actor/session behavior.
The default build has no TBA dependency.

### Telegram Rust network simulator

The upstream mtproto-testserver speaks MTProto, **not Bot API HTTP**. Do not
substitute it for an HTTP Bot API oracle. Its sibling mtproto-netsim is a
real TCP impairment simulator and supports loopback forwarding independently
of the protocol. Use it as a separate GPL-2.0-or-later process; never link
it into the MIT teloxide crate or change our Rust MSRV. The adapter is
explicitly GPL and built in a temporary archive of the exact official
upstream commit, with its own Rust 1.96.1 and upstream Cargo.lock:

```sh
bash fuzz/entity-proptest/netsim/build.sh "$MTPROTO_ENGINE_CHECKOUT" "$BUILD/netsim-sidecar"
export MTPROTO_NETSIM_SIDECAR="$BUILD/netsim-sidecar"
cargo +1.85.1 test --locked --manifest-path fuzz/entity-proptest/Cargo.toml \
    --features netsim-oracle --test netsim -- --nocapture
```

The test uses the same Bot instance before an externally controlled outage,
during it, and after recovery. No real network endpoint, credentials, or
automatic replay of non-idempotent requests. The Python standard-library
HTTP fixture validates the request and returns synthetic responses; it is
not an official server implementation. Reported elapsed times are smoke
observations, not reliable performance statistics. Extend using fixed
profiles, bounded deadlines, explicit side-effect accounting and separate
latency distributions.

### Evidence boundary

This initial draft was created through GitHub source/API inspection. No local
Cargo/rustc/rustfmt or TDLib build was available to the implementing reviewer;
new compile/link/test results, isolated lock validation, benchmark numbers,
historical release replay and exact-head formal gate are NOT RUN. The three
new direct test-only dependencies already appear in the standalone lockfile;
only this package's dependency list is adjusted, not version resolution.
Verify --locked and MSRV before declaring readiness. The parent PR's
successful tests are not evidence for the new head. Existing workflows and
production proof assumptions are untouched; stacked PR target is outside the
existing next/master workflow filters, so use an authorized explicit run or
retarget after the parent lands. No claim of whole-suite coverage or proof.
