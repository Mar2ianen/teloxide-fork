use std::time::{Duration, Instant};

use teloxide_storage::v2::{
    InMemKvStorage, KvStorage, LeaseStorage, Scope, ScopedKey, StorageError, Transaction,
    TransactionalStorage,
};
use worker::{Error, Response, Result};

pub async fn exercise() -> Result<Response> {
    async fn exercise_backend(
        backend: &(impl KvStorage<Error = StorageError> + LeaseStorage<Error = StorageError>),
        key: ScopedKey,
    ) -> std::result::Result<(), StorageError> {
        assert!(KvStorage::capabilities(backend).leases);
        assert!(LeaseStorage::capabilities(backend).leases);
        let ttl = Duration::from_secs(5);
        let live = backend.acquire(key.clone(), ttl).await?.expect("initial acquisition");
        assert!(backend.acquire(key.clone(), ttl).await?.is_none());
        assert!(backend.renew(&live, Duration::ZERO).await?);
        assert!(!backend.renew(&live, ttl).await?);
        let young = backend
            .acquire(key.clone(), Duration::from_millis(10))
            .await?
            .expect("acquisition after zero-TTL renewal");
        assert!(young.fencing_token() > live.fencing_token());
        assert!(!backend.release(&live).await?);
        // Inspect the same std clock used by Lease, not only Tokio's timer.
        let before = Instant::now();
        tokio::time::sleep(Duration::from_millis(50)).await;
        let after = Instant::now();
        assert!(after > before);
        assert!(after >= young.expires_at());
        assert!(!backend.renew(&young, ttl).await?);
        let next = backend.acquire(key, ttl).await?.expect("acquisition after elapsed TTL");
        assert!(next.fencing_token() > young.fencing_token());
        assert!(!backend.release(&young).await?);
        assert!(backend.release(&next).await?);
        Ok(())
    }

    async fn run() -> std::result::Result<(), StorageError> {
        let store = InMemKvStorage::new();
        let key = ScopedKey::new(Scope::new("probe")?, "leases")?;
        exercise_backend(&*store, key.clone()).await?;
        let tx = store.begin().await?;
        exercise_backend(&tx, key).await?;
        tx.commit().await?;
        Ok(())
    }
    run().await.map_err(|error| Error::RustError(error.to_string()))?;
    Response::from_json(&serde_json::json!({
        "std_monotonic_clock": true,
        "inmem_backend": true,
        "inmem_transaction": true,
        "acquire_renew_expiry_fencing_release": true,
    }))
}
