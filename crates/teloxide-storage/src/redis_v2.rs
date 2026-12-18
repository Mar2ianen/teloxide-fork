//! Redis implementation of the Storage V2 contracts.
//!
//! Values live in per-key hashes (`v` = value bytes, `ver` = monotonic
//! counter; a missing `v` field is a tombstone). All conditional operations
//! are single Lua scripts, which Redis executes atomically — that is the
//! only atomicity claim made here, and it holds for a single Redis node
//! (no cluster support). Key encoding is length-prefixed per namespace
//! (`v:{len}:{scope}{key}` / `l:{len}:{scope}{key}` for leases) so scopes
//! and keys containing separators can never collide.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use deadpool_redis::{redis, Runtime};
use futures::future::BoxFuture;
use redis::AsyncCommands;

use crate::v2::{
    deadline_unix_ms, now_unix_ms, Capabilities, ConditionalOutcome, InsertOutcome, KvStorage,
    Lease, LeaseStorage, Observed, ScopedKey, StorageError, Version, VersionedStorage,
};

// Counters (ver/fencing) must never pass through Lua numbers:
// Lua 5.1 tonumber is a double, exact only up to 2^53, and
// converting back can silently round a version/fencing token.
// Scripts therefore increment with HINCRBY (server-side i64),
// compare canonical decimal strings, and return HGET strings.
// Overflow of HINCRBY at i64::MAX errors instead of wrapping.

const LUA_INSERT_IF_ABSENT: &str = r"
local existing = redis.call('HGET', KEYS[1], 'v')
if existing then
  return {0, existing, redis.call('HGET', KEYS[1], 'ver')}
end
redis.call('HINCRBY', KEYS[1], 'ver', 1)
redis.call('HSET', KEYS[1], 'v', ARGV[1])
return {1, redis.call('HGET', KEYS[1], 'ver')}
";

const LUA_PUT: &str = r"
redis.call('HINCRBY', KEYS[1], 'ver', 1)
redis.call('HSET', KEYS[1], 'v', ARGV[1])
return redis.call('HGET', KEYS[1], 'ver')
";

const LUA_REMOVE: &str = r"
if redis.call('HEXISTS', KEYS[1], 'v') == 1 then
  redis.call('HINCRBY', KEYS[1], 'ver', 1)
  redis.call('HDEL', KEYS[1], 'v')
end
return 1
";

const LUA_REPLACE_IF_VERSION: &str = r"
local ver = redis.call('HGET', KEYS[1], 'ver') or '0'
local current = redis.call('HGET', KEYS[1], 'v')
if current and ver == ARGV[1] then
  redis.call('HINCRBY', KEYS[1], 'ver', 1)
  redis.call('HSET', KEYS[1], 'v', ARGV[2])
  return {1}
end
return {0, current or false, ver}
";

const LUA_REMOVE_IF_VERSION: &str = r"
local ver = redis.call('HGET', KEYS[1], 'ver') or '0'
local current = redis.call('HGET', KEYS[1], 'v')
if current and ver == ARGV[1] then
  redis.call('HINCRBY', KEYS[1], 'ver', 1)
  redis.call('HDEL', KEYS[1], 'v')
  return {1}
end
return {0, current or false, ver}
";

const LUA_ACQUIRE: &str = r"
local deadline = tonumber(redis.call('HGET', KEYS[1], 'deadline') or '0')
if deadline > tonumber(ARGV[1]) then return 0 end
redis.call('HINCRBY', KEYS[1], 'fencing', 1)
redis.call('HSET', KEYS[1], 'deadline', ARGV[2])
return redis.call('HGET', KEYS[1], 'fencing')
";

const LUA_RENEW: &str = r"
local fencing = redis.call('HGET', KEYS[1], 'fencing') or '0'
local deadline = tonumber(redis.call('HGET', KEYS[1], 'deadline') or '0')
if fencing == ARGV[1] and deadline > tonumber(ARGV[2]) then
  redis.call('HSET', KEYS[1], 'deadline', ARGV[3])
  return 1
end
return 0
";

const LUA_RELEASE: &str = r"
local stored = redis.call('HGET', KEYS[1], 'fencing')
if not stored then return 0 end
if stored == ARGV[1] then
  redis.call('HSET', KEYS[1], 'deadline', 0)
  return 1
end
return 0
";

/// Redis-backed V2 storage (KV + versioned CAS + leases via Lua scripts).
pub struct RedisKvStorage {
    pool: deadpool_redis::Pool,
}

fn backend_err(err: redis::RedisError) -> StorageError {
    StorageError::Backend(Box::new(err))
}

fn encode(prefix: &str, key: &ScopedKey) -> String {
    format!("{prefix}:{}:{}{}", key.scope().as_str().len(), key.scope().as_str(), key.key())
}

fn counter(bytes: &[u8]) -> Option<u64> {
    let value = std::str::from_utf8(bytes).ok()?.parse::<i64>().ok()?;
    u64::try_from(value).ok()
}

fn invalid_kv_reply() -> StorageError {
    StorageError::Backend(Box::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "invalid Redis key-value reply",
    )))
}

fn kv_fields(reply: redis::Value) -> Result<Vec<redis::Value>, StorageError> {
    match reply {
        redis::Value::Array(fields) => Ok(fields),
        _ => Err(invalid_kv_reply()),
    }
}

fn kv_value(reply: redis::Value) -> Result<Option<Vec<u8>>, StorageError> {
    match reply {
        redis::Value::Nil => Ok(None),
        redis::Value::BulkString(bytes) => Ok(Some(bytes)),
        _ => Err(invalid_kv_reply()),
    }
}

fn kv_version(reply: redis::Value, present: bool) -> Result<u64, StorageError> {
    let redis::Value::BulkString(bytes) = reply else {
        return Err(invalid_kv_reply());
    };
    counter(&bytes).filter(|counter| !present || *counter > 0).ok_or_else(invalid_kv_reply)
}

fn kv_put_acknowledged(reply: redis::Value) -> Result<(), StorageError> {
    kv_version(reply, true).map(|_| ())
}

fn kv_remove_acknowledged(reply: redis::Value) -> Result<(), StorageError> {
    match reply {
        redis::Value::Int(1) => Ok(()), // Removal is idempotent, including on an absent key.
        _ => Err(invalid_kv_reply()),
    }
}

fn kv_observed(key: &ScopedKey, reply: redis::Value) -> Result<Observed, StorageError> {
    let [value, version]: [redis::Value; 2] =
        kv_fields(reply)?.try_into().map_err(|_| invalid_kv_reply())?;
    let value = kv_value(value)?;
    let counter = match (value.is_some(), version) {
        (false, redis::Value::Nil) => 0, // A key not yet written has no stored counter.
        (present, version) => kv_version(version, present)?,
    };
    let version = Version::new(0, key.clone(), counter);
    Ok(match value {
        Some(value) => Observed::Present { value, version },
        None => Observed::Absent { version },
    })
}

fn kv_insert_outcome(key: &ScopedKey, reply: redis::Value) -> Result<InsertOutcome, StorageError> {
    use redis::Value::{BulkString, Int};
    let mut fields = kv_fields(reply)?.into_iter();
    match (fields.next(), fields.next(), fields.next(), fields.next()) {
        (Some(Int(1)), Some(version), None, None) => {
            kv_version(version, true)?;
            Ok(InsertOutcome::Inserted)
        }
        (Some(Int(0)), Some(BulkString(value)), Some(version), None) => {
            let version = Version::new(0, key.clone(), kv_version(version, true)?);
            Ok(InsertOutcome::Existing { value, version })
        }
        _ => Err(invalid_kv_reply()),
    }
}

fn kv_cas_outcome(
    key: &ScopedKey,
    reply: redis::Value,
) -> Result<ConditionalOutcome, StorageError> {
    use redis::Value::Int;
    let mut fields = kv_fields(reply)?.into_iter();
    match (fields.next(), fields.next(), fields.next(), fields.next()) {
        (Some(Int(1)), None, None, None) => Ok(ConditionalOutcome::Applied),
        (Some(Int(0)), Some(value), Some(version), None) => {
            let value = kv_value(value)?;
            let counter = kv_version(version, value.is_some())?;
            let current = value.map(|value| (value, Version::new(0, key.clone(), counter)));
            Ok(ConditionalOutcome::Changed { current })
        }
        _ => Err(invalid_kv_reply()),
    }
}

fn invalid_lease_reply() -> StorageError {
    StorageError::Backend(Box::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "invalid lease script reply",
    )))
}

fn lease_acquisition_fencing(reply: redis::Value) -> Result<Option<u64>, StorageError> {
    match reply {
        // The script returns a Lua integer only when an existing lease is held.
        redis::Value::Int(0) => Ok(None),
        // On success HGET returns the exact decimal string, including values
        // that are too large to represent as a Lua number.
        redis::Value::BulkString(bytes) => {
            let fencing =
                counter(&bytes).filter(|value| *value > 0).ok_or_else(invalid_lease_reply)?;
            Ok(Some(fencing))
        }
        _ => Err(invalid_lease_reply()),
    }
}

fn lease_mutation_applied(reply: redis::Value) -> Result<bool, StorageError> {
    match reply {
        redis::Value::Int(0) => Ok(false),
        redis::Value::Int(1) => Ok(true),
        _ => Err(invalid_lease_reply()),
    }
}

impl RedisKvStorage {
    /// Connects to Redis at `url` (single node; cluster is not supported).
    /// The pool is created lazily by deadpool; connectivity is proven on
    /// first use.
    pub fn open(url: &str) -> Result<Arc<Self>, StorageError> {
        let config = deadpool_redis::Config::from_url(url);
        let pool = config
            .create_pool(Some(Runtime::Tokio1))
            .map_err(|e| StorageError::Backend(Box::new(e)))?;
        Ok(Arc::new(Self { pool }))
    }

    async fn eval_raw(
        &self,
        script: &str,
        encoded_key: String,
        args: &[Vec<u8>],
    ) -> Result<redis::Value, StorageError> {
        let mut conn = self.pool.get().await.map_err(|e| StorageError::Backend(Box::new(e)))?;
        // Raw EVAL: avoids depending on the redis crate's `script` feature.
        let mut cmd = redis::cmd("EVAL");
        cmd.arg(script).arg(1).arg(&encoded_key);
        for arg in args {
            cmd.arg(arg);
        }
        cmd.query_async(&mut conn).await.map_err(backend_err)
    }
}

impl KvStorage for RedisKvStorage {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        Capabilities { versioned_cas: true, leases: true, transactions: false }
    }

    fn get(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Option<Vec<u8>>, StorageError>> {
        let pool = self.pool.clone();
        let encoded = encode("v", key);
        Box::pin(async move {
            let mut conn = pool.get().await.map_err(|e| StorageError::Backend(Box::new(e)))?;
            let value = conn.hget(&encoded, "v").await.map_err(backend_err)?;
            kv_value(value)
        })
    }

    fn put(&self, key: ScopedKey, value: Vec<u8>) -> BoxFuture<'static, Result<(), StorageError>> {
        let this = self.clone_handle();
        Box::pin(async move {
            kv_put_acknowledged(this.eval_raw(LUA_PUT, encode("v", &key), &[value]).await?)
        })
    }

    fn remove(&self, key: &ScopedKey) -> BoxFuture<'static, Result<(), StorageError>> {
        let this = self.clone_handle();
        let encoded = encode("v", key);
        Box::pin(
            async move { kv_remove_acknowledged(this.eval_raw(LUA_REMOVE, encoded, &[]).await?) },
        )
    }
}

impl VersionedStorage for RedisKvStorage {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        KvStorage::capabilities(self)
    }

    fn observe(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Observed, StorageError>> {
        let pool = self.pool.clone();
        let encoded = encode("v", key);
        let key_owned = key.clone();
        Box::pin(async move {
            let mut conn = pool.get().await.map_err(|e| StorageError::Backend(Box::new(e)))?;
            let fields = conn.hmget(&encoded, vec!["v", "ver"]).await.map_err(backend_err)?;
            kv_observed(&key_owned, fields)
        })
    }

    fn insert_if_absent(
        &self,
        key: ScopedKey,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<InsertOutcome, StorageError>> {
        let this = self.clone_handle();
        Box::pin(async move {
            let outcome = this.eval_raw(LUA_INSERT_IF_ABSENT, encode("v", &key), &[value]).await?;
            kv_insert_outcome(&key, outcome)
        })
    }

    fn replace_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, StorageError>> {
        let this = self.clone_handle();
        let key_owned = key.clone();
        Box::pin(async move {
            let Some(expected_counter) = expected.counter_for(0, &key_owned) else {
                // Foreign token: report current state, write nothing.
                let observed = this.observe(&key_owned).await?;
                let current = match observed {
                    Observed::Present { value, version } => Some((value, version)),
                    Observed::Absent { .. } => None,
                };
                return Ok(ConditionalOutcome::Changed { current });
            };
            let outcome = this
                .eval_raw(
                    LUA_REPLACE_IF_VERSION,
                    encode("v", &key_owned),
                    &[expected_counter.to_string().into_bytes(), value],
                )
                .await?;
            kv_cas_outcome(&key_owned, outcome)
        })
    }

    fn remove_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, StorageError>> {
        let this = self.clone_handle();
        let key_owned = key.clone();
        Box::pin(async move {
            let Some(expected_counter) = expected.counter_for(0, &key_owned) else {
                let observed = this.observe(&key_owned).await?;
                let current = match observed {
                    Observed::Present { value, version } => Some((value, version)),
                    Observed::Absent { .. } => None,
                };
                return Ok(ConditionalOutcome::Changed { current });
            };
            let outcome = this
                .eval_raw(
                    LUA_REMOVE_IF_VERSION,
                    encode("v", &key_owned),
                    &[expected_counter.to_string().into_bytes()],
                )
                .await?;
            kv_cas_outcome(&key_owned, outcome)
        })
    }
}

impl LeaseStorage for RedisKvStorage {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        KvStorage::capabilities(self)
    }

    fn acquire(
        &self,
        key: ScopedKey,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<Option<Lease>, StorageError>> {
        let this = self.clone_handle();
        Box::pin(async move {
            let now = now_unix_ms();
            let deadline = deadline_unix_ms(now, ttl)?;
            let local_deadline = Instant::now()
                .checked_add(ttl)
                .ok_or(StorageError::Unsupported("lease ttl out of representable range"))?;
            let outcome = this
                .eval_raw(
                    LUA_ACQUIRE,
                    encode("l", &key),
                    &[now.to_string().into_bytes(), deadline.to_string().into_bytes()],
                )
                .await?;
            Ok(lease_acquisition_fencing(outcome)?
                .map(|fencing| Lease::from_parts(key, fencing, local_deadline)))
        })
    }

    fn renew(
        &self,
        lease: &Lease,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<bool, StorageError>> {
        let lease = lease.clone();
        let this = self.clone_handle();
        Box::pin(async move {
            let outcome = this
                .eval_raw(
                    LUA_RENEW,
                    encode("l", lease.key()),
                    &[
                        lease.fencing_token().to_string().into_bytes(),
                        now_unix_ms().to_string().into_bytes(),
                        deadline_unix_ms(now_unix_ms(), ttl)?.to_string().into_bytes(),
                    ],
                )
                .await?;
            lease_mutation_applied(outcome)
        })
    }

    fn release(&self, lease: &Lease) -> BoxFuture<'static, Result<bool, StorageError>> {
        let lease = lease.clone();
        let this = self.clone_handle();
        Box::pin(async move {
            let outcome = this
                .eval_raw(
                    LUA_RELEASE,
                    encode("l", lease.key()),
                    &[lease.fencing_token().to_string().into_bytes()],
                )
                .await?;
            lease_mutation_applied(outcome)
        })
    }
}

impl RedisKvStorage {
    fn clone_handle(&self) -> Arc<Self> {
        Arc::new(Self { pool: self.pool.clone() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v2::Scope;

    fn key(scope: &str, key: &str) -> ScopedKey {
        ScopedKey::new(Scope::new(scope).unwrap(), key).unwrap()
    }

    fn test_url() -> String {
        std::env::var("TELOXIDE_STORAGE_TEST_REDIS_URL")
            .unwrap_or_else(|_| "redis://127.0.0.1:7779/15".to_owned())
    }

    fn unique_scope(tag: &str) -> String {
        format!("v2-{tag}-{}", std::process::id())
    }

    #[test]
    fn redis_kv_reply_classes_preserve_empty_bytes_tombstones_and_exact_counters() {
        use redis::Value::{Array, BulkString, Int, Nil};

        let key = key("contract", "reply");
        let counter = (1_u64 << 53) + 1;
        let version = || BulkString(counter.to_string().into_bytes());
        let present = || BulkString(Vec::new());
        assert_eq!(kv_value(Nil).unwrap(), None);
        assert_eq!(kv_value(present()).unwrap(), Some(Vec::new()));
        kv_put_acknowledged(version()).unwrap();
        kv_remove_acknowledged(Int(1)).unwrap();

        for (fields, expected) in [(vec![Nil, Nil], 0), (vec![Nil, version()], counter)] {
            let Observed::Absent { version } = kv_observed(&key, Array(fields)).unwrap() else {
                panic!("expected absent");
            };
            assert_eq!(version.counter_for(0, &key), Some(expected));
        }
        let Observed::Present { value, version: stored } =
            kv_observed(&key, Array(vec![present(), version()])).unwrap()
        else {
            panic!("expected an explicitly stored empty value");
        };
        assert!(value.is_empty());
        assert_eq!(stored.counter_for(0, &key), Some(counter));

        assert!(matches!(
            kv_insert_outcome(&key, Array(vec![Int(1), version()])).unwrap(),
            InsertOutcome::Inserted
        ));
        let InsertOutcome::Existing { value, version: stored } =
            kv_insert_outcome(&key, Array(vec![Int(0), present(), version()])).unwrap()
        else {
            panic!("expected existing value");
        };
        assert!(value.is_empty());
        assert_eq!(stored.counter_for(0, &key), Some(counter));

        assert!(matches!(
            kv_cas_outcome(&key, Array(vec![Int(1)])).unwrap(),
            ConditionalOutcome::Applied
        ));
        assert!(matches!(
            kv_cas_outcome(&key, Array(vec![Int(0), Nil, BulkString(b"0".to_vec())])).unwrap(),
            ConditionalOutcome::Changed { current: None }
        ));
        let ConditionalOutcome::Changed { current: Some((value, stored)) } =
            kv_cas_outcome(&key, Array(vec![Int(0), present(), version()])).unwrap()
        else {
            panic!("expected a changed present value");
        };
        assert!(value.is_empty());
        assert_eq!(stored.counter_for(0, &key), Some(counter));
    }

    #[test]
    fn redis_kv_reply_classes_report_internal_type_mismatches() {
        use redis::Value::{Array, BulkString, Int, Nil};

        let key = key("contract", "reply");
        let errors = [
            kv_value(Int(0)).unwrap_err(),
            kv_put_acknowledged(Nil).unwrap_err(),
            kv_remove_acknowledged(Nil).unwrap_err(),
            kv_observed(&key, Array(vec![BulkString(Vec::new()), Nil])).unwrap_err(),
            kv_insert_outcome(&key, Array(vec![Int(0), Nil])).unwrap_err(),
            kv_cas_outcome(&key, Array(vec![Int(0), Nil])).unwrap_err(),
        ];
        for error in errors {
            let StorageError::Backend(error) = error else { panic!("expected backend error") };
            let error = error.downcast_ref::<std::io::Error>().expect("local decode error");
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        }
    }

    #[tokio::test]
    #[cfg_attr(not(CI_REDIS), ignore)]
    async fn redis_kv_and_cas_reply_classes_preserve_all_normal_outcomes() {
        let storage = RedisKvStorage::open(&test_url()).unwrap();
        let k = key(&unique_scope("reply-classes"), "data");
        let foreign_key = key(&unique_scope("reply-classes"), "foreign");
        let Observed::Absent { version: never_written } = storage.observe(&k).await.unwrap() else {
            panic!("expected a key with no value or counter");
        };
        assert_eq!(storage.get(&k).await.unwrap(), None);
        storage.remove(&k).await.unwrap();

        assert!(matches!(
            storage.insert_if_absent(k.clone(), Vec::new()).await.unwrap(),
            InsertOutcome::Inserted
        ));
        assert_eq!(storage.get(&k).await.unwrap(), Some(Vec::new()));
        let InsertOutcome::Existing { value, version } =
            storage.insert_if_absent(k.clone(), vec![1]).await.unwrap()
        else {
            panic!("expected an existing empty value");
        };
        assert!(value.is_empty());
        assert!(matches!(
            storage.replace_if_version(&k, never_written, vec![2]).await.unwrap(),
            ConditionalOutcome::Changed { current: Some((value, _)) } if value.is_empty()
        ));

        let Observed::Absent { version: foreign } = storage.observe(&foreign_key).await.unwrap()
        else {
            panic!("expected an unrelated absent key");
        };
        assert!(matches!(
            storage.remove_if_version(&k, foreign).await.unwrap(),
            ConditionalOutcome::Changed { current: Some((value, _)) } if value.is_empty()
        ));
        assert!(matches!(
            storage.replace_if_version(&k, version.clone(), vec![3]).await.unwrap(),
            ConditionalOutcome::Applied
        ));
        assert!(matches!(
            storage.remove_if_version(&k, version).await.unwrap(),
            ConditionalOutcome::Changed { current: Some((value, _)) } if value == [3]
        ));
        let Observed::Present { version, .. } = storage.observe(&k).await.unwrap() else {
            panic!("expected the replacement value");
        };
        assert!(matches!(
            storage.remove_if_version(&k, version.clone()).await.unwrap(),
            ConditionalOutcome::Applied
        ));
        assert!(matches!(
            storage.replace_if_version(&k, version, vec![4]).await.unwrap(),
            ConditionalOutcome::Changed { current: None }
        ));
        let Observed::Absent { version } = storage.observe(&k).await.unwrap() else {
            panic!("expected a tombstone with a stored counter");
        };
        assert!(version.counter_for(0, &k).unwrap() > 0);
        storage.put(k.clone(), vec![5]).await.unwrap();
        assert_eq!(storage.get(&k).await.unwrap(), Some(vec![5]));
        storage.remove(&k).await.unwrap();
        assert_eq!(storage.get(&k).await.unwrap(), None);
    }

    #[test]
    fn redis_lease_reply_classes_preserve_fencing_and_ordinary_outcomes() {
        use redis::Value;

        assert_eq!(lease_acquisition_fencing(Value::Int(0)).unwrap(), None);
        for fencing in [1, (1_i64 << 53) + 1, i64::MAX] {
            let reply = Value::BulkString(fencing.to_string().into_bytes());
            assert_eq!(lease_acquisition_fencing(reply).unwrap(), Some(fencing as u64));
        }
        assert!(!lease_mutation_applied(Value::Int(0)).unwrap());
        assert!(lease_mutation_applied(Value::Int(1)).unwrap());
    }

    #[test]
    fn redis_lease_reply_classes_reject_internal_type_mismatches() {
        use redis::Value;

        let assert_backend_type_error = |error| match error {
            StorageError::Backend(error) => {
                let error = error.downcast_ref::<std::io::Error>().expect("local decode error");
                assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
            }
            other => panic!("expected backend type error, got {other:?}"),
        };
        // A missing value is not a reported contention or ownership outcome.
        assert_backend_type_error(lease_acquisition_fencing(Value::Nil).unwrap_err());
        assert_backend_type_error(lease_mutation_applied(Value::Nil).unwrap_err());
    }

    #[test]
    fn redis_capability_views_match_without_connecting() {
        let storage = RedisKvStorage::open("redis://127.0.0.1:1/0").unwrap();
        crate::v2::capability_contract::assert_cas_and_lease_views(
            &*storage,
            Capabilities { versioned_cas: true, leases: true, transactions: false },
        );
    }

    #[tokio::test]
    #[cfg_attr(not(CI_REDIS), ignore)]
    async fn redis_v2_contract() {
        let storage = RedisKvStorage::open(&test_url()).unwrap();
        let scope = unique_scope("contract");
        let k = key(&scope, "chat-1");

        let first = storage.insert_if_absent(k.clone(), b"a".to_vec()).await.unwrap();
        assert!(matches!(first, InsertOutcome::Inserted));
        let second = storage.insert_if_absent(k.clone(), b"b".to_vec()).await.unwrap();
        match second {
            InsertOutcome::Existing { value, .. } => assert_eq!(value, b"a"),
            InsertOutcome::Inserted => panic!("second insert must not win"),
        }

        let Observed::Present { version, .. } = storage.observe(&k).await.unwrap() else {
            panic!("expected present");
        };
        storage.remove(&k).await.unwrap();
        storage.put(k.clone(), b"same".to_vec()).await.unwrap();
        let outcome = storage.replace_if_version(&k, version, b"stale".to_vec()).await.unwrap();
        assert!(matches!(outcome, ConditionalOutcome::Changed { .. }));
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"same".as_slice()));

        let lease_key = key(&scope, "job-1");
        let first =
            storage.acquire(lease_key.clone(), Duration::from_secs(5)).await.unwrap().unwrap();
        assert!(storage
            .acquire(lease_key.clone(), Duration::from_secs(5))
            .await
            .unwrap()
            .is_none());
        assert!(storage.renew(&first, Duration::from_secs(5)).await.unwrap());
        assert!(storage.release(&first).await.unwrap());
        let second =
            storage.acquire(lease_key.clone(), Duration::from_secs(5)).await.unwrap().unwrap();
        assert!(second.fencing_token() > first.fencing_token());
        assert!(!storage.renew(&first, Duration::from_secs(5)).await.unwrap());
        assert!(storage.release(&second).await.unwrap());
    }

    #[tokio::test]
    #[cfg_attr(not(CI_REDIS), ignore)]
    async fn redis_counters_stay_exact_above_2pow53() {
        // Hunt (Redis precision): version/fencing counters must stay
        // exact above 2^53, where Lua tonumber (double) rounds.
        // Seeding near-boundary values directly and requiring exact
        // CAS/acquire outcomes fails under float arithmetic in Lua.
        let storage = RedisKvStorage::open(&test_url()).unwrap();
        let scope = unique_scope("precision");
        let k = key(&scope, "chat-1");
        let boundary: i64 = 9_007_199_254_740_993; // 2^53 + 1
        {
            let mut conn = storage.pool.get().await.unwrap();
            let _: () = conn.hset(encode("v", &k), "v", b"seeded".as_slice()).await.unwrap();
            let _: () = conn.hset(encode("v", &k), "ver", boundary.to_string()).await.unwrap();
        }
        let Observed::Present { version, .. } = storage.observe(&k).await.unwrap() else {
            panic!("expected present");
        };
        assert_eq!(version.counter_for(0, &k), Some(boundary as u64));
        // Stale-token leg (reviewer note): a token one below the
        // boundary must NOT match — under float comparison both
        // sides would round to the same double and falsely apply.
        let stale = Version::new(0, k.clone(), boundary as u64 - 1);
        let stale_outcome = storage.replace_if_version(&k, stale, b"stale".to_vec()).await.unwrap();
        assert!(
            matches!(stale_outcome, ConditionalOutcome::Changed { .. }),
            "stale token below 2^53 boundary must not apply: {stale_outcome:?}"
        );
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"seeded".as_slice()));
        let outcome = storage.replace_if_version(&k, version, b"next".to_vec()).await.unwrap();
        assert!(
            matches!(outcome, ConditionalOutcome::Applied),
            "exact CAS token above 2^53 must apply: {outcome:?}"
        );
        let Observed::Present { version: after, .. } = storage.observe(&k).await.unwrap() else {
            panic!("expected present after CAS");
        };
        assert_eq!(after.counter_for(0, &k), Some(boundary as u64 + 1));

        let lease_key = key(&scope, "job-1");
        {
            let mut conn = storage.pool.get().await.unwrap();
            let _: () =
                conn.hset(encode("l", &lease_key), "fencing", boundary.to_string()).await.unwrap();
            let _: () = conn.hset(encode("l", &lease_key), "deadline", "0").await.unwrap();
        }
        let lease =
            storage.acquire(lease_key.clone(), Duration::from_secs(30)).await.unwrap().unwrap();
        assert_eq!(lease.fencing_token(), boundary as u64 + 1);
        let stale = Lease::from_parts(
            lease_key.clone(),
            boundary as u64,
            std::time::Instant::now() + Duration::from_secs(30),
        );
        assert!(!storage.release(&stale).await.unwrap(), "stale fencing must not release");
        assert!(storage.release(&lease).await.unwrap());
    }

    #[tokio::test]
    #[cfg_attr(not(CI_REDIS), ignore)]
    async fn redis_version_overflow_does_not_change_the_value() {
        let storage = RedisKvStorage::open(&test_url()).unwrap();
        let k = key(&unique_scope("overflow"), "chat");
        storage.put(k.clone(), b"original".to_vec()).await.unwrap();
        {
            let mut connection = storage.pool.get().await.unwrap();
            let _: () = connection.hset(encode("v", &k), "ver", i64::MAX).await.unwrap();
        }
        let Observed::Present { version, .. } = storage.observe(&k).await.unwrap() else {
            panic!("expected present");
        };
        assert_eq!(version.counter_for(0, &k), Some(i64::MAX as u64));

        assert!(storage.put(k.clone(), b"changed".to_vec()).await.is_err());
        assert!(storage.remove(&k).await.is_err());
        assert!(storage
            .replace_if_version(&k, version.clone(), b"changed".to_vec())
            .await
            .is_err());
        assert!(storage.remove_if_version(&k, version).await.is_err());
        let Observed::Present { version, value } = storage.observe(&k).await.unwrap() else {
            panic!("an overflow must not remove the record");
        };
        assert_eq!(value, b"original");
        assert_eq!(version.counter_for(0, &k), Some(i64::MAX as u64));
    }
    #[tokio::test]
    #[cfg_attr(not(CI_REDIS), ignore)]
    async fn redis_release_is_idempotent_only_until_reacquisition() {
        let storage = RedisKvStorage::open(&test_url()).unwrap();
        let lease_key = key(&unique_scope("lease-release"), "job-1");
        let ttl = Duration::from_secs(30);

        let first = storage.acquire(lease_key.clone(), ttl).await.unwrap().unwrap();
        assert_eq!(first.fencing_token(), 1);
        assert!(storage.release(&first).await.unwrap());
        assert!(storage.release(&first).await.unwrap());

        let second = storage.acquire(lease_key, ttl).await.unwrap().unwrap();
        assert!(second.fencing_token() > first.fencing_token());
        assert!(!storage.release(&first).await.unwrap());
        assert!(!storage.renew(&first, ttl).await.unwrap());
        assert!(storage.release(&second).await.unwrap());
        assert!(storage.release(&second).await.unwrap());
    }
}
