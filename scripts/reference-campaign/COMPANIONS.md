# Companion checks on one immutable candidate

Run these once on the same clean, approved commit as the
[local semantic campaign](MULTIDAY.md). Do not count fixed fixtures, repeated
builds, native hosts or proof invocations as new generated cases. Verify
`git rev-parse HEAD` against `CANDIDATE_SHA` before and after each lane. Keep one
evidence directory per lane outside the checkout: exact command, toolchain,
lock/source SHA or image digest, full log, executed/ignored counts, and result.
A successful command selecting zero tests is not a pass. Missing tools,
services, fixtures, or runner capacity are **not run**, not green.

The examples run in Bash from the repository root. Unless a section pins
another toolchain, use a previously provisioned native Rust `1.100.1` and
the candidate's check-in lockfiles. Start with `CARGO_BUILD_JOBS=2` and an
isolated `CARGO_TARGET_DIR` per checkout/toolchain. Fetch public dependencies
separately before going offline; loopback fixtures are local protocols, not
external network access.

## Local, after dependency prefetch

| Lane | What counts | Not covered by that result |
| --- | --- | --- |
| TDLib UTF-16 | Valid boundaries/offset/selected text against the native reference | The local strict policy for invalid boundaries is not TDLib equivalence |
| Rich Serde | Positive wire semantics in JSON default and arbitrary precision, native RON/CBOR, both tag orders where tested | Not arbitrary payloads, and not a claim that generic late-tag decimal geo works |
| Loopback HTTP / NetSim | Public request classification and one explicitly reissued request after a simulated outage | No live Bot API, MTProto protocol conformance or guarantee of automatic retries |
| Scheduler / Drafter | Fixed bounded models and scripted lifecycle, fake clocks/backends | No throughput, queue stress, live Telegram or delivery guarantee |
| Storage | Exact backend and feature graph, disposable stores | No Redis/PostgreSQL evidence from in-process backend results |

### UTF-16 primitive oracle

Reuse the **exact** native oracle bound in the build record: TDLib
`f10611ee1f03f91ddae8185483a1ccfd3d664668` and TBA
`5df614c91dab8662cfbb24a501ec89949fdcfebb`, also pinned in
[entity-tdlib-oracle.yml](../../.github/workflows/entity-tdlib-oracle.yml).
Record the oracle binary SHA-256. Run the existing shared-domain property
once with a recorded budget/seed:

```bash
TDLIB_MARKDOWN_ORACLE="$ORACLE" TDLIB_ORACLE_CASES=512 TDLIB_ORACLE_SEED=175176177 \
  cargo +1.94.0 test --offline --locked --manifest-path fuzz/entity-proptest/Cargo.toml \
    --features tdlib-oracle --test tdlib_primitives utf16_shared_domain -- --exact --nocapture
```

This lane is separate from Lean and from the renderer. The native oracle
runs locally after its C++ build and Cargo prefetch; no live service.

### Rich wire and loopback HTTP

These are exact positive Rich fixture names, not an unrestricted run of the
whole test file. The RON and CBOR fixtures use the crate's locked versions.
The HTTP cases run in-process with synthetic data or on loopback only.

```bash
for profile in plain arbitrary_precision; do
  features=()
  [[ $profile == plain ]] || features=(--features serde_json/arbitrary_precision)
  for fixture in rich_blocks_keep_genuine_fractional_numbers \
    concrete_inline_article_preserves_rich_content_in_both_field_orders \
    tagged_inline_article_rich_text_sources_roundtrip_ron_and_cbor \
    tagged_inline_rich_quote_preserves_nested_styles_across_formats; do
    cargo +1.100.1 test --offline --locked -p telorite-core --no-default-features \
      "${features[@]}" --test rich_input_wire "$fixture" -- --exact
  done
done
for fixture in custom_api_prefix_preserves_all_http_transport_entrypoints \
  retry_after_parameter_classes_match_across_http_routes \
  fault_matrix_held_response_client_timeout_is_network \
  fault_matrix_cancel_during_held_response_sends_no_second_request; do
  cargo +1.100.1 test --offline --locked -p telorite-core \
    --test transport_fault_matrix "$fixture" -- --exact
done
cargo +1.100.1 test --offline --locked -p telorite-core --test polling_conflict_wire
```

NetSim additionally requires the standalone GPL test-sidecar (not a shipped
dependency): `TelegramMessenger/mtproto-engine` at
`f2807beb89bc0d33dd4613a1d6297fa1096f7362`, built with Rust `1.96.1`.
Prefetch its separate lock graph; use Python 3 for the local HTTP fixture.
This is the single ordinary-connectivity case, not a network probe:

```bash
CARGO_NET_OFFLINE=true bash fuzz/entity-proptest/netsim/build.sh "$MTPROTO_TREE" "$NETSIM"
MTPROTO_NETSIM_SIDECAR="$NETSIM" cargo +1.94.0 test --offline --locked \
  --manifest-path fuzz/entity-proptest/Cargo.toml --features netsim-oracle \
  --test netsim same_bot_recovers_after_simulated_outage -- --exact --nocapture
```

### Scheduler, Drafter and embedded storage

```bash
cargo +1.100.1 test --offline --locked -p telorite-core --lib \
  outbound::scheduler::tests::bounded_model_
cargo +1.100.1 test --offline --locked -p telorite --features drafter \
  --test drafter_state_oracle
cargo +1.100.1 test --offline --locked -p telorite-storage --no-default-features \
  --lib v2::tests
cargo +1.100.1 test --offline --locked -p telorite-storage --no-default-features \
  --features sqlite-storage-rustls --lib sqlite_v2::tests
cargo +1.100.1 test --offline --locked -p telorite --no-default-features \
  --features sqlite-storage-rustls,rustls-native-roots --test sqlite_filename
cargo +1.100.1 test --offline --locked -p telorite-storage --no-default-features \
  --features turso-storage --lib turso_v2::tests
```

Record scheduler trace bounds and Drafter fixture results, not a broad
completeness claim. SQLite uses the locked SQLx build graph; Turso is the
locked `0.9.0-pre.10` embedded SDK, not a remote service. Record exact
lock/toolchain and the executed WAL/MVCC, rollback/reopen, prior 0.8.4 fixture,
and concurrency test names. No network service is needed for InMem, SQLite or
embedded Turso after dependencies are cached.

### PostgreSQL and Redis on disposable loopback services

Use separate disposable hosts/databases or loopback-only containers and
synthetic credentials; never point the tests at application data. PostgreSQL
matches the CI image index
`mirror.gcr.io/library/postgres@sha256:ffa9a6909478743bc0d0ad74a0540bba05b2986730665aa4ad8b092ec0422553`;
record the resolved platform digest and `SHOW server_version`. CI installs
`redis-server` from the Ubuntu image and does **not** pin its package version.
For a repeatable local comparison, freeze the selected Redis binary/image
digest and record `redis-server --version`; keep RESP2 and RESP3 results
distinct if both are tested. Do not equate an unversioned package with the
cached Redis fixture. Preload packages/images and start the services before
the offline Rust step.

```bash
TELOXIDE_STORAGE_TEST_POSTGRES_URL="$DISPOSABLE_PG_LOOPBACK_URL" \
  cargo +1.100.1 test --offline --locked -p telorite-storage --no-default-features \
    --features postgres-storage-rustls --lib postgres_v2::tests \
    -- --include-ignored --test-threads=1
TELOXIDE_STORAGE_TEST_REDIS_URL="$DISPOSABLE_REDIS_LOOPBACK_URL" \
  cargo +1.100.1 test --offline --locked -p telorite-storage --no-default-features \
    --features redis-storage --lib redis_v2::tests \
    -- --include-ignored --test-threads=1
```

Ordinary local builds otherwise ignore service tests. Preserve the count of
actual service-backed tests, not only the lazy/typed unit controls. These V2
commands do not replace the legacy dialogue serializer/service matrix in
[ci.yml](../../.github/workflows/ci.yml).

## Exact release evidence

### Codegen: two independent checks, not one Rust build

Pin the backend to the **candidate's** `tools/tba-full-codegen/run.sh` commit
and verify the standalone method manifest resolves the same pin. Prefetch both
Cargo graphs and check the backend checkout SHA and cleanliness. The
full-tree script normally fetches GitHub; for offline review use the same
verified backend CLI against its clean local checkout. Preserve the command,
both artifact counts, frozen IR digests, and exact backend SHA:

```bash
export RUSTFMT="$(rustup which --toolchain nightly-2026-04-01 rustfmt)"
gzip -dc docs/bot-api-10.5/api.html.gz > "$EVIDENCE/api-10.5.html"
cargo +nightly-2026-04-01 run --offline --locked \
  --manifest-path tools/bot-api-dom/ir-builder/Cargo.toml -- \
  check "$EVIDENCE/api-10.5.html" tools/bot-api-dom/expected-ir.json .
cmp tools/bot-api-dom/expected-ir.json crates/teloxide-core/src/codegen/bot_api_ir.json
cargo +nightly-2026-04-01 run --offline --locked \
  --manifest-path tools/tba-backend-parity/Cargo.toml -- --check
cargo +1.85.1 run --offline --locked --manifest-path "$TBA_BACKEND/Cargo.toml" \
  --bin tba-codegen -- --verify-teloxide --teloxide-current-types \
  --teloxide-existing-tree "$PWD" --teloxide-expected-commit "$CANDIDATE_SHA" \
  --teloxide-profiles-dir "$TBA_BACKEND/tests/fixtures" --rustfmt "$RUSTFMT"
git diff --exit-code
```

For this generation layout expect 210 method artifacts and 272 full
artifacts; any count or pin change requires independent review. The hosted
[reference workflow](../../.github/workflows/prerelease-reference.yml)
also regenerates both passes twice; local replay does not substitute for it.

### Native Tier 2 and real Workerd

Use [release-tier2-platforms.yml](../../.github/workflows/release-tier2-platforms.yml)
on the exact approved canonical candidate. Native Rust `1.100.1` covers
macOS 26 ARM64, Windows 2025 x64, Windows 11 ARM64, Ubuntu 26.04 ARM64, and
the actual FreeBSD 14.4 guest. The
[native script](../../.github/scripts/release-tier2-native.sh) asserts host
and source SHA and executes three ordinary lifecycle cases in each native
environment. A cross-compile or a Linux replay is not a native execution.

The same job runs portable WASM in Node `24.24.0` with
`beta-2026-12-05` and the real Workerd fixture, separately. Workerd is
`1.20261110.1`, Miniflare `5.20261110.1-beta` (npm lock); the ABI-specific
workers-rs and wasm-bindgen commits are checked by
[setup-workers.sh](../../experiments/cloudflare-tokio/setup-workers.sh).
The setup fetches pinned public sources on a cold machine. Record the
separate Node plain/with-auth and actual Workerd request/SQLite/Durable
Object test results. The GitHub admission check needs network/authorized
GitHub read access; it does not run code or publish a release:

```bash
python3 scripts/release-tier2-admission.py "$VERSION" "$CANDIDATE_SHA" "$TIER2_RUN_ID"
```

Retain one matching workflow attempt for all eight jobs. A local smoke,
sandbox preview or branch bootstrap does not satisfy this release check.

### Lean executable comparisons and source-linked Formal

The oracle projects bind Lean `v4.35.0`; provisioning the exact Nix dev
environment, lockfiles, Lean, and Rust target toolchains is separate from
the offline Rust comparison. Follow the exact environment and extraction
steps in [utf16-verification.yml](../../.github/workflows/utf16-verification.yml)
(Lean-Rust flake revision `f916ea9e7e1747281e161255562f1ae8c29601a5`,
`cargo-lean-rust 0.5.0`, pinned Aeneas/Charon). Build both oracles
from the same candidate and record their digests/version output:

```bash
( cd verification/utf16/oracle && lake build utf16Oracle )
( cd verification/storage/oracle && lake build storageOracle )
TELOXIDE_UTF16_LEAN_ORACLE="$PWD/verification/utf16/oracle/.lake/build/bin/utf16Oracle" \
  cargo +nightly-2025-06-12 test --offline --locked -p telorite-core \
    --features full --test utf16_lean_differential -- --ignored
TELOXIDE_STORAGE_LEAN_ORACLE="$PWD/verification/storage/oracle/.lake/build/bin/storageOracle" \
  cargo +nightly-2025-06-12 test --offline --locked -p telorite-storage \
    --test scope_lean_differential -- --ignored
```

Both commands explicitly enable the intended ignored executable tests.
This does not certify fresh Rust extraction, Lean proofs or configuration
admission: require the actual Formal job and the appropriate deep run on the
exact candidate, and record which proof steps actually executed.
