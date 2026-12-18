# Local semantic reference campaign

Run this on an isolated local checkout, after review, with a prebuilt TDLib
render oracle from the pinned sources in the entity-oracle workflow and a
clean upstream Teloxide v0.17.0 checkout (commit
fc4a1592fc9c610ea04c40b36f6e84b78d98ee50). It does not send requests to Telegram
or run network or security probes.

    python3 scripts/reference-campaign/run.py \
      --upstream /path/to/upstream-v0.17.0 \
      --oracle /path/to/tdlib-oracle/render-oracle \
      --out /path/to/new-results --cases 100000 \
      --seed 156159 --seed 271828 --seed 314159

The campaign compares typed MessageEntity and ChatId wire projections in the
common valid domain with upstream, then runs the existing TDLib primitive and
MarkdownV2/HTML renderer differentials with each seed. It compares semantic
values, not JSON object ordering. It does not claim coverage of unsupported
markup, send behavior, malformed traffic or all Bot API methods.

The output directory must be empty. It captures the candidate and upstream
commits, oracle checksum, toolchain, generated corpora, standalone Cargo
lockfiles, native logs, lane results and the first mismatch. Preserve the
directory when reporting a failure. The smoke option --corpus-only checks
generation without building adapters. A full run requires both offline Cargo
graphs pre-fetched. Adding repeated --seed values is the way to scale; do not
type the same seed twice. Start with --cases 32 before allocating a long run.

## GitHub Actions

Dispatch **Pre-release semantic references** on the exact candidate branch.
Run `smoke` first; `release` expands each selected property to 100,000
cases, across three fixed seeds. Three job families check:

- ordinary shared-domain wire values against pinned Teloxide, and rendered
  MarkdownV2/HTML plus text primitives against pinned TDLib;
- valid Telegram URL builder/parser round-trips, fixed link/offset cases,
  and the recorded URL reference corpus (not a new live reference);
- IR tests and both codegen parity checks twice against the committed tree.

GitHub only enables manual dispatch once the workflow is registered on the
default branch. Before then, the same checks can be triggered deliberately
by pushing the **same candidate commit** to an ephemeral branch named
`release-validation/smoke-<label>` (32 cases) or
`release-validation/full-<label>` (100,000 cases). A push to any other branch,
or opening/updating a PR, does not trigger this workflow. A validation-branch
push does not merge or publish anything. Inspect Actions on the validation
branch; its results are not a required PR gate. Delete the validation branch
once the report has been saved.

Each lane has a job timeout and distinct artifacts; failures in one seed
do not cancel its siblings. Artifacts retain logs, corpora and adapter lock
files, not binaries. The CI runner uses `--prefetch` to resolve the adapter
lockfiles and preload the Cargo cache; compilation and comparisons then
run offline. Existing pull-request gates are unchanged. This workflow does
not publish, deploy, or contact the live Telegram Bot API.

For independent offline runs over multiple days, see the
[sealed local campaign runbook](MULTIDAY.md). It does not replace these jobs.
