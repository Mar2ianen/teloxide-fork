# Formal CI: toolchain preparation and reuse

The required Formal job reruns the proofs and executable oracle on the
merge candidate. A toolchain cache, if enabled, would only replace the
work of obtaining the same pinned tools. It would not be a proof cache.

## Hosted measurements

| Scope | Cold | Warm or restored | Evidence |
| --- | ---: | ---: | --- |
| Pinned Nix tool and shell closure | 837 s | 226 s | [Closure benchmark](https://github.com/Mar2ianen/teloxide-fork/actions/runs/48879379863) |
| Full required Formal job for the rendering/runtime batch | 32m25s | Not measured | [PR #790](https://github.com/Mar2ianen/teloxide-fork/actions/runs/49531972760) |

The closure experiment restored on a fresh runner. Warm time included
download (31 s), import (135 s), and pinned shell/tool verification
(57 s). The cold producer also paid 65 s to export, split and hash the
closure, then 24 s to upload it. Reusing an already produced closure
saved 611 s in that individual measurement. Rebuilding the producer
for every PR would add a dependency and does not provide that saving.

The required #790 job spent 17m31s building the pinned tools, about 13 s
restoring Lake dependencies, and 8m04s running negative proof scenarios.
The closure benchmark did not remove the production negative scenarios;
it did not time them. These are individual runs, not an estimate of
median CI latency.

Earlier controls are separate: the [dependency-restore
experiment](https://github.com/Mar2ianen/teloxide-fork/actions/runs/48269170861)
restored a compiler/dependency artifact on a fresh runner, and the
[no-Nix-client experiment](https://github.com/Mar2ianen/teloxide-fork/actions/runs/48282309027)
used a sealed prebuilt bundle. Neither demonstrated persistent, trusted
reuse across PR runs.

## Acceptance bar for a production cache

- Build the closure only from reviewed, pinned inputs on a trusted
  ref. A PR runner must never be able to populate the artifact consumed
  by another PR or supply its own expected digest.
- Bind any restored closure to the exact flake and platform, verify
  provenance and integrity before use, and fall back to the existing
  pinned build on a miss or rejection. Do not select by a prefix key.
- Rerun extraction, locked obligations, configuration checks, the
  executable oracle, negative/recovery scenarios and clean-checkout
  verification on the exact candidate; store no outputs for those
  steps in the toolchain cache.
- Measure cache hit and miss end-to-end including runner queue,
  transfer/verification, and fallbacks before changing the required
  workflow. Exercise a mismatched input and a corrupt archive as
  restores that must be rejected.

No production workflow, merge check, or permissions change is made by
this report.
