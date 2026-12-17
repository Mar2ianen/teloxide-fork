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
