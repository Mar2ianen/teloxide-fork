# teloxide-storage

Storage backends and contracts for [teloxide](https://github.com/Mar2ianen/teloxide-fork)
dialogues and applications: in-memory, SQLite, PostgreSQL and Redis dialogue
storages with the `Storage`/`AtomicStorage` traits (behind the `dialogue`
feature), plus the foundation for the Storage V2 contracts (scoped keys,
versioned CAS, leases/fencing) which needs no `teloxide-core`.

The `teloxide` crate re-exports these types from
`teloxide::dispatching::dialogue` for compatibility; new code may depend on
this crate directly.
