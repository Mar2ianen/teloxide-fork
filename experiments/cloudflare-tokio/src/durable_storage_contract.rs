//! Synthetic local fixture for the actual Storage V2 adapter. Do not deploy.
use std::{
    sync::{Mutex, OnceLock},
    time::Duration,
};

use teloxide_storage::{
    v2::{
        ConditionalOutcome, InMemKvStorage, InsertOutcome, KvStorage, LeaseStorage, Observed,
        Scope, ScopedKey, StorageError, Transaction, TransactionalStorage, Version,
        VersionedStorage,
    },
    DurableObjectSqliteStorage,
};
use worker::{durable_object, DurableObject, Env, Error, Method, Request, Response, Result, State};

const PAYLOAD: &[u8] = &[0, 128, 255, 42];

#[durable_object(fetch)]
pub struct DurableStorageContract {
    state: State,
    storage: OnceLock<DurableObjectSqliteStorage>,
    race: Mutex<Option<Version>>,
}

impl DurableObject for DurableStorageContract {
    fn new(state: State, _env: Env) -> Self {
        Self { state, storage: OnceLock::new(), race: Mutex::new(None) }
    }

    async fn fetch(&self, req: Request) -> Result<Response> {
        if self.storage.get().is_none() {
            let storage =
                DurableObjectSqliteStorage::open(self.state.storage().sql()).map_err(failure)?;
            let _ = self.storage.set(storage);
        }
        let storage = self.storage.get().expect("initialized");
        let race_key = key("race", "expected");
        match (req.method(), req.path().as_str()) {
            (Method::Post, "/probe/durable-storage/contract") => {
                let outcome = self.contract(storage).await.map_err(failure)?;
                Response::from_json(&serde_json::json!({
                    "leases": true,
                    "transactions": true,
                    "lease_fencing_first": outcome.fencing_first,
                    "lease_fencing_second": outcome.fencing_second,
                    "lease_fencing_third": outcome.fencing_third,
                    "lease_fencing_fourth": outcome.fencing_fourth,
                    "tx_rollback_discarded": true,
                    "tx_commit_applied": true,
                    "tx_cas_mismatch_stays_usable": true,
                    "tx_nested_begin_conflict": true,
                    "tx_lease": true,
                    "tx_lease_conflict_rejected": outcome.tx_lease_conflict_rejected,
                    "intervening_lease_intact": outcome.intervening_lease_intact,
                }))
            }
            (Method::Post, "/probe/durable-storage/prepare") => {
                storage.put(race_key.clone(), PAYLOAD.to_vec()).await.map_err(failure)?;
                let (_, token) = present(storage, &race_key).await.map_err(failure)?;
                *self.race.lock().expect("race lock") = Some(token);
                Response::from_json(&true)
            }
            (Method::Post, "/probe/durable-storage/first" | "/probe/durable-storage/second") => {
                let token = self.race.lock().expect("race lock").clone().expect("race prepared");
                let payload = if req.path().ends_with("/first") { vec![1] } else { vec![2] };
                let result =
                    storage.replace_if_version(&race_key, token, payload).await.map_err(failure)?;
                Response::from_json(&matches!(result, ConditionalOutcome::Applied))
            }
            (Method::Get, "/probe/durable-storage/race") => {
                Response::from_json(&storage.get(&race_key).await.map_err(failure)?)
            }
            (Method::Get, "/probe/durable-storage/lease-after-restart") => {
                // The fourth lease was left expiring (50 ms TTL); outlive it
                // here so the restarted acquire is deterministic.
                tokio::time::sleep(Duration::from_millis(75)).await;
                let lease = storage
                    .acquire(key("contract", "lease"), Duration::from_secs(60))
                    .await
                    .map_err(failure)?
                    .expect("lease acquisition after restart");
                Response::from_json(&serde_json::json!({ "fencing": lease.fencing_token() }))
            }
            (Method::Get, "/probe/durable-storage/persisted") => {
                let key = key("contract", "restart");
                Response::from_json(&storage.get(&key).await.map_err(failure)?)
            }
            _ => Response::error("unknown storage fixture path", 404),
        }
    }
}

impl DurableStorageContract {
    async fn contract(
        &self,
        storage: &DurableObjectSqliteStorage,
    ) -> std::result::Result<ContractOutcome, StorageError> {
        let caps = KvStorage::capabilities(storage);
        assert!(caps.versioned_cas && caps.leases && caps.transactions);
        assert!(LeaseStorage::capabilities(storage).leases);
        assert!(TransactionalStorage::capabilities(storage).transactions);
        let a = key("scope:a", "ключ:'?{}");
        let b = key("scope:b", "ключ:'?{}");
        let memory = InMemKvStorage::new();
        assert_eq!(storage.get(&a).await?, None);
        let Observed::Absent { version: absent } = storage.observe(&a).await? else {
            panic!("new key is not absent")
        };
        storage.remove(&a).await?;
        // Creating a future must not write before it is polled.
        drop(storage.put(a.clone(), vec![3]));
        assert_eq!(storage.get(&a).await?, None);
        assert!(matches!(
            storage.insert_if_absent(a.clone(), PAYLOAD.to_vec()).await?,
            InsertOutcome::Inserted
        ));
        let (_, before) = present(storage, &a).await?;
        let InsertOutcome::Existing { value, version: losing_insert } =
            storage.insert_if_absent(a.clone(), vec![9]).await?
        else {
            panic!("second insert overwrote existing entry")
        };
        assert_eq!(value, PAYLOAD);
        storage.put(b.clone(), Vec::new()).await?;
        assert_eq!(storage.get(&b).await?, Some(Vec::new())); // distinct from
                                                              // tombstone
        assert_changed(
            storage.replace_if_version(&b, before.clone(), vec![9]).await?,
            Some(Vec::new()),
        );
        assert_changed(
            storage.replace_if_version(&a, absent, vec![9]).await?,
            Some(PAYLOAD.to_vec()),
        );

        memory.put(a.clone(), PAYLOAD.to_vec()).await?;
        let Observed::Present { version: foreign, .. } = memory.observe(&a).await? else {
            panic!("in-memory negative control must have a token")
        };
        assert_changed(
            storage.replace_if_version(&a, foreign, vec![9]).await?,
            Some(PAYLOAD.to_vec()),
        );
        assert_changed(
            memory.replace_if_version(&a, before.clone(), vec![9]).await?,
            Some(PAYLOAD.to_vec()),
        );
        let reopened = DurableObjectSqliteStorage::open(self.state.storage().sql())?;
        assert_changed(
            reopened.replace_if_version(&a, before.clone(), vec![9]).await?,
            Some(PAYLOAD.to_vec()),
        );

        let clone = storage.clone();
        assert!(matches!(
            clone.remove_if_version(&a, losing_insert).await?,
            ConditionalOutcome::Applied
        ));
        assert_changed(storage.remove_if_version(&a, before.clone()).await?, None);
        storage.remove(&a).await?;
        storage.put(a.clone(), PAYLOAD.to_vec()).await?;
        assert_changed(
            storage.replace_if_version(&a, before, vec![9]).await?,
            Some(PAYLOAD.to_vec()),
        );
        let (_, fresh) = present(storage, &a).await?;
        assert!(matches!(
            storage.replace_if_version(&a, fresh, vec![5]).await?,
            ConditionalOutcome::Applied
        ));
        assert_eq!(storage.get(&a).await?, Some(vec![5]));
        assert_eq!(storage.get(&b).await?, Some(Vec::new()));

        // Fixture setup only: the production backend always moves the
        // counter via supported V2 operations. Exercise exact i64 FFI with
        // values that cannot round-trip through JavaScript Number.
        let wide = key("contract", "wide");
        let sql = self.state.storage().sql();
        sql.exec(
            "INSERT INTO teloxide_storage_v2 VALUES ('contract', 'wide', X'2A', 9007199254740993)",
            None,
        )
        .expect("seed wide integer");
        let (_, version) = present(storage, &wide).await?;
        assert!(matches!(
            storage.replace_if_version(&wide, version.clone(), vec![6]).await?,
            ConditionalOutcome::Applied
        ));
        assert_changed(storage.replace_if_version(&wide, version, vec![9]).await?, Some(vec![6]));

        let max = key("contract", "max");
        sql.exec(
            "INSERT INTO teloxide_storage_v2 VALUES ('contract', 'max', X'2A', \
             9223372036854775807)",
            None,
        )
        .expect("seed exhausted counter");
        assert!(storage.put(max.clone(), vec![9]).await.is_err());
        assert_eq!(storage.get(&max).await?, Some(vec![42]));

        // Leases: exclusion, renew, release, fencing monotonicity, expiry.
        let lease_key = key("contract", "lease");
        let first = storage
            .acquire(lease_key.clone(), Duration::from_secs(60))
            .await?
            .expect("first lease acquisition");
        assert!(storage.acquire(lease_key.clone(), Duration::from_secs(60)).await?.is_none());
        assert!(storage.renew(&first, Duration::from_secs(60)).await?);
        assert!(storage.release(&first).await?);
        let second = storage
            .acquire(lease_key.clone(), Duration::from_secs(60))
            .await?
            .expect("lease reacquisition after release");
        assert!(second.fencing_token() > first.fencing_token());
        assert!(!storage.renew(&first, Duration::from_secs(60)).await?);
        assert!(!storage.release(&first).await?);
        assert!(storage.release(&second).await?);
        let short = storage
            .acquire(lease_key.clone(), Duration::from_millis(50))
            .await?
            .expect("short lease acquisition");
        assert!(short.fencing_token() > second.fencing_token());
        tokio::time::sleep(Duration::from_millis(75)).await;
        assert!(!storage.renew(&short, Duration::from_secs(60)).await?);
        let third = storage
            .acquire(lease_key.clone(), Duration::from_millis(50))
            .await?
            .expect("lease acquisition after expiry");
        assert!(third.fencing_token() > short.fencing_token());
        // `third` is deliberately left to expire; the after-restart route
        // outlives it and must observe a strictly larger fencing token.

        // Transactions: rollback discards, commit applies.
        let tx_a = key("contract", "tx-a");
        let tx_b = key("contract", "tx-b");
        storage.remove(&tx_a).await?;
        storage.remove(&tx_b).await?;
        let tx = storage.begin().await?;
        tx.put(tx_a.clone(), vec![1]).await?;
        tx.put(tx_b.clone(), vec![2]).await?;
        tx.rollback().await?;
        assert_eq!(storage.get(&tx_a).await?, None);
        assert_eq!(storage.get(&tx_b).await?, None);

        let tx = storage.begin().await?;
        tx.put(tx_a.clone(), vec![5]).await?;
        tx.commit().await?;
        assert_eq!(storage.get(&tx_a).await?, Some(vec![5]));

        // A CAS mismatch inside a transaction is an outcome, not a doom:
        // the transaction stays usable and a later commit still applies.
        let (_, stale) = present(storage, &tx_a).await?;
        let tx = storage.begin().await?;
        tx.put(tx_a.clone(), vec![9]).await?;
        assert_changed(tx.replace_if_version(&tx_a, stale, vec![7]).await?, Some(vec![9]));
        tx.put(tx_b.clone(), vec![3]).await?;
        tx.commit().await?;
        assert_eq!(storage.get(&tx_a).await?, Some(vec![9]));
        assert_eq!(storage.get(&tx_b).await?, Some(vec![3]));

        // A second begin on the same handle family conflicts while active.
        let tx = storage.begin().await?;
        assert!(matches!(storage.begin().await, Err(StorageError::VersionConflict)));
        tx.rollback().await?;

        // Leases acquired inside a transaction commit with it.
        let tx_lease_key = key("contract", "tx-lease");
        let tx = storage.begin().await?;
        let tx_lease =
            tx.acquire(tx_lease_key.clone(), Duration::from_secs(60)).await?.expect("tx lease");
        tx.commit().await?;
        assert!(storage.acquire(tx_lease_key.clone(), Duration::from_secs(60)).await?.is_none());
        assert!(storage.release(&tx_lease).await?);

        // Lease replay pre-check: a lease recorded in a transaction whose
        // key was meanwhile acquired through a separately opened handle
        // must be rejected at commit WITHOUT consuming the intervening
        // lease. The tx acquire is buffered (the DB row is still absent),
        // so the intervening autocommit acquire on handle B succeeds;
        // commit replay then sees fencing=1 with a live deadline,
        // mismatching the recorded absent-row expectation, and must fail
        // with VersionConflict leaving B's lease intact. A distinct key
        // keeps the lease_fencing sequence above untouched.
        let conflict_key = key("contract", "tx-lease-conflict");
        let tx = storage.begin().await?;
        let tx_lease_conflict =
            tx.acquire(conflict_key.clone(), Duration::from_secs(60)).await?.expect("tx lease");
        let intervening = DurableObjectSqliteStorage::open(self.state.storage().sql())?;
        let intervening_lease = intervening
            .acquire(conflict_key.clone(), Duration::from_secs(60))
            .await?
            .expect("intervening lease acquisition");
        assert_eq!(tx_lease_conflict.fencing_token(), intervening_lease.fencing_token());
        let tx_lease_conflict_rejected =
            matches!(tx.commit().await, Err(StorageError::VersionConflict));
        assert!(tx_lease_conflict_rejected);
        let intervening_lease_intact =
            intervening.renew(&intervening_lease, Duration::from_secs(60)).await?;
        assert!(intervening_lease_intact);
        assert!(intervening.release(&intervening_lease).await?);

        storage.put(key("contract", "restart"), PAYLOAD.to_vec()).await?;
        Ok(ContractOutcome {
            fencing_first: first.fencing_token(),
            fencing_second: second.fencing_token(),
            fencing_third: short.fencing_token(),
            fencing_fourth: third.fencing_token(),
            tx_lease_conflict_rejected,
            intervening_lease_intact,
        })
    }
}

struct ContractOutcome {
    fencing_first: u64,
    fencing_second: u64,
    fencing_third: u64,
    fencing_fourth: u64,
    tx_lease_conflict_rejected: bool,
    intervening_lease_intact: bool,
}

fn key(scope: &str, key: &str) -> ScopedKey {
    ScopedKey::new(Scope::new(scope).expect("fixture scope"), key).expect("fixture key")
}

async fn present(
    storage: &DurableObjectSqliteStorage,
    key: &ScopedKey,
) -> std::result::Result<(Vec<u8>, Version), StorageError> {
    let Observed::Present { value, version } = storage.observe(key).await? else {
        panic!("fixture expected a present row")
    };
    Ok((value, version))
}

fn assert_changed(result: ConditionalOutcome, expected: Option<Vec<u8>>) {
    let ConditionalOutcome::Changed { current } = result else {
        panic!("wrong version was accepted")
    };
    assert_eq!(current.map(|(value, _)| value), expected);
}

fn failure(error: StorageError) -> Error {
    Error::RustError(error.to_string())
}

pub async fn exercise(req: Request, env: &Env) -> Result<Response> {
    env.durable_object("PROBE_STORAGE")?.get_by_name("v2-contract")?.fetch_with_request(req).await
}
