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

## Cloudflare Workers

The primary Teloxide Wasm target is `wasm32-unknown-emscripten` with
Cloudflare Tokio. Bare Wasm is an additional portability profile.

The [Teloxide Workers experiment](https://github.com/Mar2ianen/teloxide-fork/tree/next/experiments/cloudflare-tokio) uses SQLite-backed Durable
Objects through the Workers SDK and checks persistence after a local
workerd restart. It does not expose a `teloxide-storage` backend or test
native SQLite/SQLx dialogue storage on Workers. It is not D1 support.
