# Outbound scheduler and request delivery

Inherit root and core instructions. Consult the existing [scheduler documentation](../../../../docs/OUTBOUND_SCHEDULER.md).

- Own the canonical low-level outbound scheduler, queue/actor, delivery classification, request adaptor, outbox contracts and observability. Framework/drafter consume this layer; do not duplicate it downstream.
- Preserve per-scope ordering, rate limits, fairness/admission, cancellation, shutdown and backpressure according to the documented contract. Bound queues and pending work; do not add unbounded retries or detached workers.
- Distinguish definitely unsent, definitely completed and ambiguous outcomes. Never automatically repeat a potentially externally visible operation after ambiguous delivery without authorized idempotency/reconciliation. Do not claim exactly-once Telegram delivery without proof of that end-to-end guarantee.
- Do not hold shared locks across unnecessary I/O or copy payloads simply to route them. Preserve outbox durability/acknowledgement ordering and persistence compatibility where promised. Never log private payloads or credentials.
- Use deterministic time/transport, failure injection, concurrency and shutdown tests. Check rate-limit classification, cancellation races, queue saturation, ambiguous effects, crash/recovery and compatibility against the released behavior. Benchmark hot paths and resource growth.
- Formalize changed pure scheduling/transition, ordering and classification invariants in Lean. Liveness, runtime fairness, storage durability and network effects remain separate obligations; do not label a local safety theorem as an end-to-end delivery proof.

- Prefer existing deterministic time facilities for backoff, `retry_after`, queue deadlines and cancellation tests. Exercise relevant bounded interleavings, asserting observable request count, ordering and state, not just elapsed wall time. A new concurrency model/tool is separately authorized and does not replace Lean or runtime tests.
