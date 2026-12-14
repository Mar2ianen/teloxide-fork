# teloxide-storage — dialogue storage and Storage V2

Evidence: batch [B7](../batches/B7-teloxide-storage.md) at `00e24f93`,
re-verified spot-wise on `60ef6e74`. Batch ran lib tests 40/40 PASS
(sqlite/dialogue/atomic/cbor/bincode features) and reproduced B7-D01/D02/D05
with out-of-tree probes (deleted). Turso/Postgres/Redis/Cloudflare backends
were not executed in that pass.

## Architecture

Two independent generations in one crate, with no shared data layout and no
migration path between them:

- **Legacy**: `Storage`/`AtomicStorage` traits over a pluggable `Serializer`
  (JSON/CBOR/Bincode). Dialogue state keyed by chat/user.
- **V2**: `Kv`/`Versioned`/`Lease`/`Transactional` repositories over
  `ScopedKey`. CAS via single statements/Lua scripts; versions are monotonic
  counters with tombstones for ABA protection; Cloudflare backend uses
  synchronous Durable-Object SQLite with text revisions (no f64 rounding).

```mermaid
classDiagram
    class Kv {
        +get(key) Result~Option~Value~~
        +put_cas(key, value, version) Result~Version~
        +delete_cas(key, version) Result~()~
    }
    class Versioned
    class Lease {
        +acquire(key, ttl) Result~Lease~
        +renew(lease) Result~()~
    }
    class Transactional {
        +begin() Tx
    }
    Kv <|-- SqliteV2
    Kv <|-- PostgresV2
    Kv <|-- RedisV2
    Kv <|-- TursoV2
    Kv <|-- CloudflareSqliteV2
    Kv <|-- InMemV2
    Transactional <|-- SqliteTx
    Transactional <|-- PgTx
```

## Contracts (per backend — see B7 for the 10-backend table)

- CAS is single-statement/Lua per backend; versioned writes are
  monotonic-counter + tombstone. SQL is fully parameterized (batch-verified:
  no injection; the only dynamic DDL is the legacy-SQLite literal trigger list).
- Lease expiry compares client clocks on distributed backends (B7-D09) — a
  stated-in-code assumption, not a proof.
- Transaction semantics diverge per backend (B7-D03); `SqliteTx`/`PgTx` use raw
  `BEGIN` instead of `sqlx::Transaction` (B7-D01, high): a dropped transaction
  returns its connection to the pool with the transaction still open.

## Features / targets

`default = []`; per-driver weak forwards (`sqlite/postgres-storage-{nativetls,
rustls}`, `redis-storage`, `turso-storage`), legacy `sqlx` alias (dual-driver),
`dialogue`, `atomic-dialogue-storage`, `cbor/bincode-serializer`,
`cloudflare-sqlite-storage` (emscripten-only, silently no-ops elsewhere —
B7-D12). In-memory backend always compiled.

## Defects

B7-D01…D15 — see [candidate dossiers](../candidates.md) and
[defect registry](../defects.md). Independent review running.
