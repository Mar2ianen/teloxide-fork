# Atomic dialogue storage

The optional `atomic-dialogue-storage` feature adds conditional insertion to
dialogue storage. It does not change the behavior of the existing
`Storage<D>` trait, `Dialogue::get_or_default`, or
`HandlerExt::enter_dialogue`. Enable the feature and explicitly call the new
methods to opt in.

## Usage

```toml
[dependencies]
teloxide = { version = "0.21", features = ["atomic-dialogue-storage"] }
```

The version above illustrates the feature selection for a future release.
Until that release is available, use the appropriate fork revision instead.

```rust
use teloxide::{
    dispatching::dialogue::{Dialogue, InMemStorage},
    types::ChatId,
};

#[tokio::main]
async fn main() {
    let storage = InMemStorage::<String>::new();
    let dialogue = Dialogue::new(storage, ChatId(42));

    assert!(dialogue.insert_if_absent("initial".to_owned()).await.unwrap());
    assert!(!dialogue.insert_if_absent("replacement".to_owned()).await.unwrap());
    assert_eq!(dialogue.get_or_default_atomic().await.unwrap(), "initial");
}
```

Use the ordinary backend feature as well when selecting SQLite, PostgreSQL
or Redis. No new database schema or persistence format is required.

## Public API and contracts

| API | Meaning |
| --- | --- |
| `AtomicStorage<D>: Storage<D>` | Optional capability implemented by the backend |
| `insert_dialogue_if_absent(chat_id, dialogue)` | Atomically inserts only if the key does not exist |
| `Dialogue::insert_if_absent(state)` | Conditional insertion for the dialogue's chat |
| `Dialogue::get_or_default_atomic()` | Reads existing state or conditionally initializes a default |
| `AtomicStorage::erase_atomic()` | Erases the error type while retaining the capability |
| `ErasedAtomicStorage<D>` | Send + Sync trait object for atomic-capable storage |

The insertion operation returns `Ok(true)` if it inserted the candidate,
`Ok(false)` if the key already existed, or a backend error. Existing bytes
must not be overwritten even if they are unreadable. The absence check and
insertion must be indivisible with respect to other operations on the same
backend key, including operations through independent connections.

The higher-level initializer requires `D: Default + Clone + Send + 'static`.
It makes at most three storage calls:

| Initial read | Conditional insert | Follow-up read | Result |
| --- | --- | --- | --- |
| Existing state | Not called | Not called | Existing state |
| Missing | Inserted | Not called | The locally generated candidate |
| Missing | Already present | Existing state | State from the follow-up read |
| Missing | Already present | Missing | `AtomicInitError::ConcurrentRemoval` |
| Error | Not called | Not called | `AtomicInitError::Storage` |
| Missing | Error | Not called | `AtomicInitError::Storage` |
| Missing | Already present | Error | `AtomicInitError::Storage` |

A read hit does not construct a default. Each call that reaches the insertion
stage constructs one candidate; concurrent callers may construct distinct
candidates. In the absence of intervening updates or removals, one initializer
inserts and the others observe its state. This is not an exactly-once
guarantee for the execution or side effects of `Default`.

The winner returns its original candidate, not a decoded database roundtrip.
Semantic equivalence assumes an appropriate `Clone` implementation and a
roundtrip-preserving serializer. A conflict reader can observe a later update
or a reinserted value; the operation does not promise to return the first
historical winner in that case.

## Backend implementations

| Backend | Conditional insertion |
| --- | --- |
| In-memory | `HashMap::entry` under the existing map mutex |
| SQLite | `INSERT ... ON CONFLICT(chat_id) DO NOTHING`, affected row count |
| PostgreSQL | `INSERT ... ON CONFLICT(chat_id) DO NOTHING`, affected row count |
| Redis | `SETNX` and its Boolean result |
| TraceStorage | Delegates to an atomic-capable inner storage and traces the confirmed result, not the state |
| Error erasure | Delegates to the underlying atomic-capable storage and maps its error |

Database backends may serialize a candidate before testing existence. A
serialization error is an error, not evidence that the key was absent.

## Custom storage and compatibility

Implement the existing `Storage<D>` trait as before. Implement
`AtomicStorage<D>` only if the backend supports a genuine atomic
insert-if-absent primitive. Do not provide a read-then-upsert fallback: it would
violate the contract even if it worked for single-threaded callers.

```rust
use teloxide::dispatching::dialogue::{
    AtomicStorage, ErasedAtomicStorage, InMemStorage, TraceStorage,
};
use std::sync::Arc;

let storage: Arc<ErasedAtomicStorage<String>> =
    TraceStorage::new(InMemStorage::<String>::new()).erase_atomic();
```

The existing `erase()` still returns the legacy erased trait object. Use
`erase_atomic()` when the caller needs the new operation.

The feature is off by default and is not in `full`. Enabling it explicitly exposes new API but does not
automatically change the legacy dispatcher. Applications wanting atomic
initialization must invoke the explicit method from their own handler or
initialization path. The current dispatcher entry helper remains unchanged.

## Failure, cancellation and ordering

- A failed initial read never triggers a reset or insertion.
- A failed insert is returned to the caller; the initializer does not retry.
- Dropping an unpolled future does not perform an insertion.
- After polling an operation against a remote database, an error, timeout or
  cancellation can leave its outcome unknown. A server may have committed the
  insert before the caller lost the response. Do not interpret cancellation as
  rollback or automatically repeat external effects.
- A concurrent removal after a conflict can produce `ConcurrentRemoval`.
  No unbounded retry is performed.
- Ordinary `update`, `reset` and `exit` remain independent operations.
  Conditional insertion does not protect a later read-modify-write sequence
  from lost updates and does not provide a transaction across handlers.
- The storage key is the existing `ChatId`, not a user, thread or business
  connection identifier. No new partitioning or key namespace is introduced.

## Validation and verification boundary

The intended integration coverage is the existing SQLite, PostgreSQL and
Redis fixtures with JSON, CBOR and Bincode, plus in-memory storage and
tracing/error-erasure adapters. The candidate also contains controlled tests
for initial read failure, insert failure, conflict, concurrent removal, lazy
defaults and cancellation before polling.

Example targeted commands, run from the repository root:

```sh
cargo test -p teloxide --features atomic-dialogue-storage --test dialogue_atomic
cargo test -p teloxide --features "full atomic-dialogue-storage" --test sqlite
RUSTFLAGS="--cfg CI_POSTGRES" cargo test -p teloxide --features "full atomic-dialogue-storage" --test postgres
RUSTFLAGS="--cfg CI_REDIS" cargo test -p teloxide --features "full atomic-dialogue-storage" --test redis
```

The PostgreSQL and Redis commands require the services configured by the
existing test fixtures. These commands are not evidence of a successful run.
See PR #190 for actual exact-head CI and formal-verification status.

The pure initializer policy and the backend atomicity assumption are separate
verification boundaries. A proof of the former does not prove a database
transaction, serializer, asynchronous cancellation or driver implementation.
No performance improvement or proof completion is claimed by this document.

## Future extensions (not implemented)

A later Storage extension could add a versioned conditional update
(compare-and-swap) to prevent lost updates. It should define revision identity,
conflict reporting, ABA/reinsertion semantics and cancellation before selecting
backend-specific implementations. Error classification and opt-in migration
policy are separate concerns (issue #188). Avoid silently changing legacy
handlers or requiring new methods from existing downstream implementations.
