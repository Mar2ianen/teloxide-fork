//! Redis implementation of the Storage V2 contracts.
//!
//! Values live in per-key hashes (`v` = value bytes, `ver` = monotonic
//! counter; a missing `v` field is a tombstone). All conditional operations
//! are single Lua scripts, which Redis executes atomically — that is the
//! only atomicity claim made here, and it holds for a single Redis node
//! (no cluster support). Key encoding is length-prefixed per namespace
//! (`v:{len}:{scope}{key}` / `l:{len}:{scope}{key}` for leases) so scopes
//! and keys containing separators can never collide.

use std::{sync::Arc, time::Duration};

use deadpool_redis::{redis, Runtime};
use futures::future::BoxFuture;
use redis::AsyncCommands;

use crate::v2::{
    checked_instant_deadline, deadline_unix_ms, now_unix_ms, Capabilities, ConditionalOutcome,
    InsertOutcome, KvStorage, Lease, LeaseStorage, Observed, ScopedKey, StorageError, Version,
    VersionedStorage,
};

const LUA_INSERT_IF_ABSENT: &str = r"
local existing = redis.call('HGET', KEYS[1], 'v')
if existing then
  return {0, existing, redis.call('HGET', KEYS[1], 'ver')}
end
local ver = tonumber(redis.call('HGET', KEYS[1], 'ver') or '0') + 1
redis.call('HSET', KEYS[1], 'v', ARGV[1], 'ver', ver)
return {1, tostring(ver)}
";

const LUA_PUT: &str = r"
local ver = redis.call('HINCRBY', KEYS[1], 'ver', 1)
redis.call('HSET', KEYS[1], 'v', ARGV[1])
return ver
";

const LUA_REMOVE: &str = r"
if redis.call('HEXISTS', KEYS[1], 'v') == 1 then
  redis.call('HDEL', KEYS[1], 'v')
  redis.call('HINCRBY', KEYS[1], 'ver', 1)
end
return 1
";

const LUA_REPLACE_IF_VERSION: &str = r"
local ver = tonumber(redis.call('HGET', KEYS[1], 'ver') or '0')
local current = redis.call('HGET', KEYS[1], 'v')
if current and ver == tonumber(ARGV[1]) then
  redis.call('HSET', KEYS[1], 'v', ARGV[2], 'ver', ver + 1)
  return {1}
end
return {0, current or false, ver}
";

const LUA_REMOVE_IF_VERSION: &str = r"
local ver = tonumber(redis.call('HGET', KEYS[1], 'ver') or '0')
local current = redis.call('HGET', KEYS[1], 'v')
if current and ver == tonumber(ARGV[1]) then
  redis.call('HDEL', KEYS[1], 'v')
  redis.call('HSET', KEYS[1], 'ver', ver + 1)
  return {1}
end
return {0, current or false, ver}
";

const LUA_ACQUIRE: &str = r"
local deadline = tonumber(redis.call('HGET', KEYS[1], 'deadline') or '0')
if deadline > tonumber(ARGV[1]) then return 0 end
local fencing = tonumber(redis.call('HGET', KEYS[1], 'fencing') or '0') + 1
redis.call('HSET', KEYS[1], 'fencing', fencing, 'deadline', ARGV[2])
return fencing
";

const LUA_RENEW: &str = r"
local fencing = tonumber(redis.call('HGET', KEYS[1], 'fencing') or '0')
local deadline = tonumber(redis.call('HGET', KEYS[1], 'deadline') or '0')
if fencing == tonumber(ARGV[1]) and deadline > tonumber(ARGV[2]) then
  redis.call('HSET', KEYS[1], 'deadline', ARGV[3])
  return 1
end
return 0
";

const LUA_RELEASE: &str = r"
local stored = redis.call('HGET', KEYS[1], 'fencing')
if not stored then return 0 end
local fencing = tonumber(stored)
if fencing == tonumber(ARGV[1]) then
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

/// Malformed Lua replies are backend errors, never panics or silent
/// defaults (audit B7-D08): a short array or unparseable field must not
/// be read as a version/fencing of 0.
fn malformed_reply() -> StorageError {
    StorageError::Backend(Box::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "malformed Redis Lua reply",
    )))
}

fn outcome_int(outcome: &[redis::Value], idx: usize) -> Result<i64, StorageError> {
    // All Lua counters/flags in these scripts are non-negative by
    // construction; a negative value is a malformed reply, never a
    // silently clamped version/fencing token.
    outcome.get(idx).and_then(lua_int).filter(|n| *n >= 0).ok_or_else(malformed_reply)
}

fn outcome_bytes(outcome: &[redis::Value], idx: usize) -> Result<Vec<u8>, StorageError> {
    outcome.get(idx).and_then(lua_bytes).ok_or_else(malformed_reply)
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

    async fn eval(
        &self,
        script: &str,
        encoded_key: String,
        args: &[Vec<u8>],
    ) -> Result<Vec<redis::Value>, StorageError> {
        let mut conn = self.pool.get().await.map_err(|e| StorageError::Backend(Box::new(e)))?;
        // Raw EVAL: avoids depending on the redis crate's `script` feature.
        let mut cmd = redis::cmd("EVAL");
        cmd.arg(script).arg(1).arg(&encoded_key);
        for arg in args {
            cmd.arg(arg);
        }
        // Scripts return either an array (conditional ops) or a bare
        // integer (put/remove/lease ops); normalize to a vector.
        let raw: redis::Value = cmd.query_async(&mut conn).await.map_err(backend_err)?;
        Ok(match raw {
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
    ) -> Result<ConditionalOutcome, StorageError> {
        let current = match (current, version) {
            (Some(value), Some(version)) => {
                let version = Self::version_for(key, lua_int(version).ok_or_else(malformed_reply)?);
                // Lua returns `false` for an absent value; a present
                // value must be bytes. Anything else is malformed, not
                // a silent Changed{None}.
                match value {
                    redis::Value::BulkString(bytes) => Some((bytes.clone(), version)),
                    redis::Value::Boolean(false) => None,
                    _ => return Err(malformed_reply()),
                }
            }
            _ => None,
        };
        Ok(ConditionalOutcome::Changed { current })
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
            let outcome = this.eval(LUA_PUT, encode("v", &key), &[value]).await?;
            // LUA_PUT returns the new version counter (>= 1).
            if outcome_int(&outcome, 0)? < 1 {
                return Err(malformed_reply());
            }
            Ok(())
        })
    }

    fn remove(&self, key: &ScopedKey) -> BoxFuture<'static, Result<(), StorageError>> {
        let this = self.clone_handle();
        let encoded = encode("v", key);
        Box::pin(async move {
            let outcome = this.eval(LUA_REMOVE, encoded, &[]).await?;
            // LUA_REMOVE always returns 1 on success.
            if outcome_int(&outcome, 0)? != 1 {
                return Err(malformed_reply());
            }
            Ok(())
        })
    }
}

impl VersionedStorage for RedisKvStorage {
    type Error = StorageError;

    fn observe(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Observed, StorageError>> {
        let pool = self.pool.clone();
        let encoded = encode("v", key);
        let key_owned = key.clone();
        Box::pin(async move {
            let mut conn = pool.get().await.map_err(|e| StorageError::Backend(Box::new(e)))?;
            let fields: Vec<Option<Vec<u8>>> =
                conn.hmget(&encoded, vec!["v", "ver"]).await.map_err(backend_err)?;
            // A present value without a parseable version is malformed
            // (audit B7-D08 follow-up), never a silent version 0.
            let version_counter = match (
                fields.first().and_then(|f| f.as_deref()),
                fields.get(1).and_then(|f| f.as_deref()),
            ) {
                (_, Some(raw)) => std::str::from_utf8(raw)
                    .ok()
                    .and_then(|s| s.parse::<i64>().ok())
                    .filter(|n| *n >= 0)
                    .ok_or_else(malformed_reply)?,
                (Some(_), None) => return Err(malformed_reply()),
                (None, None) => 0,
            };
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
            let inserted = outcome_int(&outcome, 0)?;
            if inserted == 1 {
                return Ok(InsertOutcome::Inserted);
            }
            let existing = outcome_bytes(&outcome, 1)?;
            let version = outcome_int(&outcome, 2)?;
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
            if outcome_int(&outcome, 0)? == 1 {
                return Ok(ConditionalOutcome::Applied);
            }
            // Mismatch replies are always {0, current|false, ver} per the
            // Lua scripts; anything shorter is malformed, not Changed{None}.
            let current = outcome.get(1).ok_or_else(malformed_reply)?;
            let version = outcome.get(2).ok_or_else(malformed_reply)?;
            Self::changed_outcome(&key_owned, Some(current), Some(version))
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
            if outcome_int(&outcome, 0)? == 1 {
                return Ok(ConditionalOutcome::Applied);
            }
            // Mismatch replies are always {0, current|false, ver} per the
            // Lua scripts; anything shorter is malformed, not Changed{None}.
            let current = outcome.get(1).ok_or_else(malformed_reply)?;
            let version = outcome.get(2).ok_or_else(malformed_reply)?;
            Self::changed_outcome(&key_owned, Some(current), Some(version))
        })
    }
}

impl LeaseStorage for RedisKvStorage {
    type Error = StorageError;

    fn acquire(
        &self,
        key: ScopedKey,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<Option<Lease>, StorageError>> {
        let this = self.clone_handle();
        Box::pin(async move {
            let now = now_unix_ms();
            let deadline = deadline_unix_ms(ttl)?;
            let instant_deadline = checked_instant_deadline(ttl)?;
            let outcome = this
                .eval(
                    LUA_ACQUIRE,
                    encode("l", &key),
                    &[now.to_string().into_bytes(), deadline.to_string().into_bytes()],
                )
                .await?;
            let fencing = outcome_int(&outcome, 0)?;
            let lease = (fencing > 0)
                .then(|| Lease::from_parts(key.clone(), fencing as u64, instant_deadline));
            Ok(lease)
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
            let deadline = deadline_unix_ms(ttl)?;
            let outcome = this
                .eval(
                    LUA_RENEW,
                    encode("l", lease.key()),
                    &[
                        lease.fencing_token().to_string().into_bytes(),
                        now_unix_ms().to_string().into_bytes(),
                        deadline.to_string().into_bytes(),
                    ],
                )
                .await?;
            Ok(outcome_int(&outcome, 0)? == 1)
        })
    }

    fn release(&self, lease: &Lease) -> BoxFuture<'static, Result<bool, StorageError>> {
        let lease = lease.clone();
        let this = self.clone_handle();
        Box::pin(async move {
            let outcome = this
                .eval(
                    LUA_RELEASE,
                    encode("l", lease.key()),
                    &[lease.fencing_token().to_string().into_bytes()],
                )
                .await?;
            Ok(outcome_int(&outcome, 0)? == 1)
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
    async fn redis_lease_release_semantics_match_sql_family() {
        // Hunt D1/D2/D3 live twins (CI-executed; compile-verified
        // locally): first fencing token is 1 like every backend,
        // double-release of an unfenced token stays true while a
        // fenced-out stale release is false, and a forged
        // fencing-0 lease can never release a never-acquired key
        // (LUA_RELEASE must require an existing fencing field).
        let storage = RedisKvStorage::open(&test_url()).unwrap();
        let scope = unique_scope("lease-release");
        let lease_key = key(&scope, "job-1");

        let forged = Lease::from_parts(
            lease_key.clone(),
            0,
            std::time::Instant::now() + Duration::from_secs(30),
        );
        assert!(
            !storage.release(&forged).await.unwrap(),
            "forged fencing-0 lease must not release a never-acquired key"
        );

        let first =
            storage.acquire(lease_key.clone(), Duration::from_secs(30)).await.unwrap().unwrap();
        assert_eq!(first.fencing_token(), 1, "first fencing token must be 1");
        assert!(storage.release(&first).await.unwrap());
        assert!(storage.release(&first).await.unwrap(), "double-release stays true (D1)");

        let second =
            storage.acquire(lease_key.clone(), Duration::from_secs(30)).await.unwrap().unwrap();
        assert!(second.fencing_token() > first.fencing_token());
        assert!(!storage.release(&first).await.unwrap(), "stale release after reacquire");
        assert!(!storage.renew(&first, Duration::from_secs(30)).await.unwrap());
        assert!(storage.release(&second).await.unwrap());
        assert!(storage.release(&second).await.unwrap());
    }
}
