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

With default features disabled, the V2 contracts and in-memory byte/CAS
operations build on `wasm32-unknown-unknown` without Tokio or native drivers.
Enable only the storage features your target can run; native SQLite,
PostgreSQL, Redis and Turso are opt-in. The plain-WASM control does not
exercise in-memory leases (which use the native monotonic clock), SQL
drivers, or a Cloudflare-specific storage backend.

## Cloudflare Workers

The [Teloxide Workers experiment](https://github.com/Mar2ianen/teloxide-fork/tree/next/experiments/cloudflare-tokio) uses SQLite-backed Durable
Objects through the Workers SDK and checks persistence after a local
workerd restart. It does not expose a `teloxide-storage` backend or test
native SQLite/SQLx dialogue storage on Workers. It is not D1 support.
