//! Synthetic local fixture for the actual Storage V2 adapter. Do not deploy.
use std::sync::{Mutex, OnceLock};

use teloxide_storage::{
    v2::{
        Capabilities, ConditionalOutcome, InMemKvStorage, InsertOutcome, KvStorage, LeaseStorage,
        Observed, Scope, ScopedKey, StorageError, Transaction, TransactionalStorage, Version,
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
                self.contract(storage).await.map_err(failure)?;
                Response::from_json(&true)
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
    ) -> std::result::Result<(), StorageError> {
        let caps = Capabilities { versioned_cas: true, leases: false, transactions: false };
        assert_eq!(KvStorage::capabilities(storage), caps);
        assert_eq!(VersionedStorage::capabilities(storage), caps);
        let a = key("scope:a", "ключ:'?{}");
        let b = key("scope:b", "ключ:'?{}");
        let memory = InMemKvStorage::new();
        let caps = Capabilities { versioned_cas: true, leases: true, transactions: true };
        assert_eq!(KvStorage::capabilities(&*memory), caps);
        assert_eq!(VersionedStorage::capabilities(&*memory), caps);
        assert_eq!(LeaseStorage::capabilities(&*memory), caps);
        assert_eq!(TransactionalStorage::capabilities(&*memory), caps);
        let tx = memory.begin().await?;
        let caps = Capabilities { transactions: false, ..caps };
        assert_eq!(KvStorage::capabilities(&tx), caps);
        assert_eq!(VersionedStorage::capabilities(&tx), caps);
        assert_eq!(LeaseStorage::capabilities(&tx), caps);
        tx.rollback().await?;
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
        assert_eq!(storage.get(&b).await?, Some(Vec::new())); // distinct from tombstone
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

        storage.put(key("contract", "restart"), PAYLOAD.to_vec()).await?;
        Ok(())
    }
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
