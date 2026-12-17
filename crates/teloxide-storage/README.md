# teloxide-storage

Storage backends and contracts for [teloxide](https://github.com/Mar2ianen/teloxide-fork)
dialogues and applications: in-memory, SQLite, PostgreSQL and Redis dialogue
storages with the `Storage`/`AtomicStorage` traits (behind the `dialogue`
feature), plus the foundation for the Storage V2 contracts (scoped keys,
versioned CAS, leases/fencing) which needs no `teloxide-core`.

The `teloxide` crate re-exports these types from
`teloxide::dispatching::dialogue` for compatibility; new code may depend on
this crate directly.

## Portable Storage V2

With default features disabled, the V2 contracts and in-memory byte KV, CAS
and transactions also run on `wasm32-unknown-unknown`. Bare Wasm has no std
monotonic clock: `InMemKvStorage` and its transactions report `leases: false`,
and lease operations return `StorageError::Unsupported`. On native and
Emscripten, leases retain expiry and fencing through `std::time::Instant`.
SQLite, PostgreSQL, Redis and Turso remain opt-in native backends.

## Backend capabilities

Storage V2 stores bytes behind validated, scoped keys; it is not an ORM,
and enabling it does not migrate existing dialogue tables or codecs.
Callers must choose a backend that supports the operations their workflow
uses. A failed CAS reports the observed state instead of writing on stale
versions. A lease is a claim with a fencing token, not a transaction.

| V2 backend | Byte KV and CAS | Expiring leases | Caller-controlled transactions |
| --- | --- | --- | --- |
| In-memory, native and Emscripten | Yes | Yes | Yes |
| In-memory, bare Wasm | Yes | No | Yes |
| SQLite, PostgreSQL, Turso (native, opt-in) | Yes | Yes | Yes |
| Redis (native, opt-in) | Yes | Yes | No |
| SQLite-backed Cloudflare Durable Object | Yes | No | No |

On a transaction conflict, restart the entire transaction. Do not retry
just the failed statement. Persistent backends and serializers remain
explicit choices; no portable consumer needs the native drivers by default.

### Native transaction lifetime

Call and await either commit or rollback to finish a transaction. Dropping
an unfinished transaction closes it to new operations. Once any operation
already in progress releases the connection, uncommitted work is rolled
back. Operations that have not entered the transaction do not keep it alive
and cannot run after it closes.

Dropping a commit future after the database has received the commit is
not proof that the commit was undone. If the outcome is uncertain, check
the stored state before retrying work with external effects.

### Upgrading SQLite and PostgreSQL V2 lease writers

Stop old lease writers before opening the database with the new version.
The first open initializes the allocator above existing lease tokens. Old
writers do not share that allocator; do not run the two versions against the
same lease tables.

A rollback removes the lease changes, not the fact that its fencing tokens
were issued. Tokens can have gaps. SQLite reserves a committed range before
taking the write lock for a transaction, and retries if another writer
supersedes the range first. A single transaction can use at most 2^20
lease acquisition attempts; on range exhaustion, start a new transaction.
PostgreSQL uses a sequence under a transaction-scoped lock for the key.
A PostgreSQL token exposed before commit is not guaranteed to survive
a server crash. Restoring an older backup can also rewind allocator state.
Before resuming after either event, reconcile any fencing watermark held
by the external resource.

The Turso backend uses the published upstream 0.9.0-pre.10 SDK. Its optional
FTS feature contains `ru_stem`, but Storage V2 does not enable FTS by default.
The native tests cover opening and reopening a checkpointed database created
with Turso 0.8.4; back up the database before upgrading and do not assume that
older engines can reopen a file written by a newer one.

Turso also persists issued fencing tokens outside caller transactions.
WAL keeps its single writer and reserves a range as in SQLite. MVCC keeps
`BEGIN CONCURRENT` and commits the allocator on a separate connection;
writers on different keys can remain active together. Results from an MVCC
transaction describe its snapshot: wait for a successful commit before acting
on lease ownership. Keep the same journal mode while V2 handles are open.
Experimental multiprocess WAL is not supported.

## Cloudflare Workers

The primary Teloxide Wasm target is `wasm32-unknown-emscripten` with
Cloudflare Tokio. Bare Wasm is an additional portability profile.

On Emscripten, the experimental `cloudflare-sqlite-storage` feature
exposes `DurableObjectSqliteStorage`. Open it once inside a SQLite-backed
Durable Object, using `state.storage().sql()`, and share cloned handles within
that object instance. Values and revisions persist across restarts, while
CAS tokens must be read again after reopening. This is not D1, native
SQLite/SQLx dialogue storage, or a cross-object transaction mechanism.

The [Workers experiment](https://github.com/Mar2ianen/teloxide-fork/tree/next/experiments/cloudflare-tokio)
checks the backend in local workerd, including persistence after a restart.
