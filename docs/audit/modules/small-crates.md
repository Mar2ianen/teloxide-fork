# Small crates — auth, macros, moderation, renderer, statistics

Evidence: batch [B8](../batches/B8-small-crates.md) (12,303 lines read;
`cargo test --all-features --lib` PASS for all five crates: auth 48, macros 8,
moderation 23, renderer 45, statistics 36; Python statistics tests skipped —
no sklearn). Renderer defects probe-verified by the batch (probes removed).
Independent review running.

## teloxide-auth
OAuth authorization-server core over Storage V2, OIDC RS256 verification
against consumer-supplied JWKS, Telegram identity, axum/RMCP adapters.
Pre-auth inputs must be capped before allocation (B8-D01); token-family
hashes grow append-only with O(n²) rotation cost (B8-D05); revocation errors
are swallowed (B8-D06).

## teloxide-macros
`BotCommands` derive family. Final command namespace is never validated
after rename rules (B8-D14); prefix/separator strings unchecked (B8-D15);
generated parse always allocates owned args (B8-D18). Only 8 in-crate tests.

## teloxide-moderation
Single-file crate (2,199 lines): prepared-action moderation pipeline.
`TargetRef` invariants unenforced (pub variants bypass validation, executors
take raw `i64` — B8-D20); cancellation window strands rows in Processing with
no recovery contract (B8-D23).

## teloxide-renderer
HTML/MarkdownV2 rendering + shared render IR. Escaping is the security
boundary: `html::link` does not escape `"` in URLs (B8-D28, high —
attribute breakout; TG HTML style requires entity escaping, `&quot;` is a
supported named entity); markdown label breakout (B8-D29); renderer panics
on hostile entities (B8-D30). TG MarkdownV2 rule: inside code/pre only `` ` ``
and `\` are escaped — the IR over-escapes (B8-D32).

## teloxide-statistics
Pure engagement/reputation/sentiment computation by default; opt-in Storage
V2 persistence. Reputation loader does not enforce its documented feature
whitelist (B8-D36); storage hotspots are O(N²) (B8-D42).

## Defects

B8-D01…D43 — see [defect registry](../defects.md); dossiers in
`candidates.md` being written. No `unsafe` in scope.
