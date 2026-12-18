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

fn lua_int(value: &redis::Value) -> Option<i64> {
    match value {
        redis::Value::Int(n) => Some(*n),
        redis::Value::BulkString(bytes) => {
            std::str::from_utf8(bytes).ok().and_then(|s| s.parse::<i64>().ok())
        }
        _ => None,
    }
}

fn lua_bytes(value: &redis::Value) -> Option<Vec<u8>> {
    match value {
        redis::Value::BulkString(bytes) => Some(bytes.clone()),
        _ => None,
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
            let fencing = std::str::from_utf8(&bytes)
                .ok()
                .and_then(|value| value.parse::<i64>().ok())
                .filter(|value| *value > 0)
                .ok_or_else(invalid_lease_reply)?;
            Ok(Some(fencing as u64))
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

    async fn eval(
        &self,
        script: &str,
        encoded_key: String,
        args: &[Vec<u8>],
    ) -> Result<Vec<redis::Value>, StorageError> {
        // Keep the existing normalization for KV scripts.
        Ok(match self.eval_raw(script, encoded_key, args).await? {
            redis::Value::Array(items) => items,
            other => vec![other],
        })
    }

    fn version_for(key: &ScopedKey, counter: i64) -> Version {
        Version::new(0, key.clone(), counter.max(0) as u64)
    }

    fn changed_outcome(
        key: &ScopedKey,
        current: Option<&redis::Value>,
        version: Option<&redis::Value>,
    ) -> ConditionalOutcome {
        let current = match (current, version) {
            (Some(value), Some(version)) => lua_bytes(value)
                .map(|value| (value, Self::version_for(key, lua_int(version).unwrap_or(0)))),
            _ => None,
        };
        ConditionalOutcome::Changed { current }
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
            let value: Option<Vec<u8>> = conn.hget(&encoded, "v").await.map_err(backend_err)?;
            Ok(value)
        })
    }

    fn put(&self, key: ScopedKey, value: Vec<u8>) -> BoxFuture<'static, Result<(), StorageError>> {
        let this = self.clone_handle();
        Box::pin(async move {
            this.eval(LUA_PUT, encode("v", &key), &[value]).await?;
            Ok(())
        })
    }

    fn remove(&self, key: &ScopedKey) -> BoxFuture<'static, Result<(), StorageError>> {
        let this = self.clone_handle();
        let encoded = encode("v", key);
        Box::pin(async move {
            this.eval(LUA_REMOVE, encoded, &[]).await?;
            Ok(())
        })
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
            let fields: Vec<Option<Vec<u8>>> =
                conn.hmget(&encoded, vec!["v", "ver"]).await.map_err(backend_err)?;
            let version_counter = fields
                .get(1)
                .and_then(|f| f.as_deref())
                .and_then(|s| std::str::from_utf8(s).ok())
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(0);
            let observed = match fields.into_iter().next().flatten() {
                Some(value) => Observed::Present {
                    value,
                    version: Self::version_for(&key_owned, version_counter),
                },
                None => {
                    Observed::Absent { version: Self::version_for(&key_owned, version_counter) }
                }
            };
            Ok(observed)
        })
    }

    fn insert_if_absent(
        &self,
        key: ScopedKey,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<InsertOutcome, StorageError>> {
        let this = self.clone_handle();
        Box::pin(async move {
            let outcome = this.eval(LUA_INSERT_IF_ABSENT, encode("v", &key), &[value]).await?;
            let inserted = lua_int(&outcome[0]).unwrap_or(0);
            if inserted == 1 {
                return Ok(InsertOutcome::Inserted);
            }
            let existing = lua_bytes(&outcome[1]).unwrap_or_default();
            let version = lua_int(&outcome[2]).unwrap_or(0);
            Ok(InsertOutcome::Existing {
                value: existing,
                version: Self::version_for(&key, version),
            })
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
                .eval(
                    LUA_REPLACE_IF_VERSION,
                    encode("v", &key_owned),
                    &[expected_counter.to_string().into_bytes(), value],
                )
                .await?;
            if lua_int(&outcome[0]) == Some(1) {
                return Ok(ConditionalOutcome::Applied);
            }
            Ok(Self::changed_outcome(&key_owned, outcome.get(1), outcome.get(2)))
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
                .eval(
                    LUA_REMOVE_IF_VERSION,
                    encode("v", &key_owned),
                    &[expected_counter.to_string().into_bytes()],
                )
                .await?;
            if lua_int(&outcome[0]) == Some(1) {
                return Ok(ConditionalOutcome::Applied);
            }
            Ok(Self::changed_outcome(&key_owned, outcome.get(1), outcome.get(2)))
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
