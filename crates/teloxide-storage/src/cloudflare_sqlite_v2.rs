//! Storage V2 over the SQLite database owned by the current Durable Object.

use std::{io, sync::Arc};

use futures::future::BoxFuture;
use worker::{SqlStorage, SqlStorageValue};

use crate::{
    cloudflare_sqlite_cas_policy::admitted_revision,
    v2::{
        Capabilities, ConditionalOutcome, InsertOutcome, KvStorage, Observed, ScopedKey,
        StorageError, Version, VersionedStorage,
    },
};

const CREATE: &str = "
    CREATE TABLE IF NOT EXISTS teloxide_storage_v2 (
        scope TEXT NOT NULL,
        entry_key TEXT NOT NULL,
        value BLOB,
        revision INTEGER NOT NULL CHECK (revision > 0),
        PRIMARY KEY (scope, entry_key)
    ) STRICT";
const READ: &str = "
    SELECT value, CAST(revision AS TEXT) FROM teloxide_storage_v2
    WHERE scope = ? AND entry_key = ?";
const PUT: &str = "
    INSERT INTO teloxide_storage_v2 (scope, entry_key, value, revision) VALUES (?, ?, ?, 1)
    ON CONFLICT(scope, entry_key) DO UPDATE SET value = excluded.value, revision = revision + 1";
const REMOVE: &str = "
    UPDATE teloxide_storage_v2 SET value = NULL, revision = revision + 1
    WHERE scope = ? AND entry_key = ? AND value IS NOT NULL";
const INSERT_IF_ABSENT: &str = "
    INSERT INTO teloxide_storage_v2 (scope, entry_key, value, revision) VALUES (?, ?, ?, 1)
    ON CONFLICT(scope, entry_key) DO UPDATE SET value = excluded.value, revision = revision + 1
    WHERE teloxide_storage_v2.value IS NULL
    RETURNING 1";
const REPLACE_IF_VERSION: &str = "
    UPDATE teloxide_storage_v2 SET value = ?, revision = revision + 1
    WHERE scope = ? AND entry_key = ? AND value IS NOT NULL AND revision = CAST(? AS INTEGER)
    RETURNING 1";

/// A scoped byte store with versioned CAS for a **SQLite-backed** Cloudflare
/// Durable Object on the single-threaded Workers runtime.
///
/// Open this inside a Durable Object with `state.storage().sql()` and keep
/// the handle for the object's lifetime. This does not open a file, make an
/// RPC, or access D1. Clones share a version identity; separately opened
/// handles do not accept each other's tokens, even in the same object.
/// Values and row revisions survive object restarts; Rust tokens do not.
///
/// The backend implements [`KvStorage`] and [`VersionedStorage`] only. It
/// retains tombstones to prevent ABA and does not implement leases or
/// caller-controlled transactions. Use a reserved table name; direct writes,
/// table drops, or point-in-time restores invalidate its version assumptions.
#[derive(Clone)]
pub struct DurableObjectSqliteStorage {
    sql: SqlStorage,
    identity: Arc<()>,
}

struct DurableVersion {
    identity: Arc<()>,
    key: ScopedKey,
    revision: i64,
}

struct Row {
    value: Option<Vec<u8>>,
    revision: i64,
}

impl DurableObjectSqliteStorage {
    /// Initialize the backend in the current object's SQLite database.
    /// Fails if the object is not backed by SQLite or initialization fails.
    pub fn open(sql: SqlStorage) -> Result<Self, StorageError> {
        let this = Self { sql, identity: Arc::new(()) };
        this.query(CREATE, Vec::new())?;
        Ok(this)
    }

    fn query(
        &self,
        statement: &str,
        bindings: Vec<SqlStorageValue>,
    ) -> Result<Option<Vec<SqlStorageValue>>, StorageError> {
        // Keep JS values within this synchronous call, with no custom unsafe
        // Send/Sync. Use the SDK's raw cursor to transfer BLOB bytes directly.
        // Consume through completion, including RETURNING with zero rows.
        let cursor = self
            .sql
            .exec(statement, bindings)
            .map_err(|_| backend_error("Durable Object SQLite statement failed"))?;
        let mut rows = cursor.raw();
        let first = rows
            .next()
            .transpose()
            .map_err(|_| backend_error("Durable Object SQLite cursor failed"))?;
        if rows.next().is_some() {
            return Err(backend_error("Durable Object SQLite returned extra rows"));
        }
        Ok(first)
    }

    fn row(&self, key: &ScopedKey) -> Result<Row, StorageError> {
        let Some(mut columns) = self.query(READ, key_bindings(key))? else {
            return Ok(Row { value: None, revision: 0 });
        };
        let row_error = || backend_error("invalid Durable Object SQLite row");
        if columns.len() != 2 {
            return Err(row_error());
        }
        let Some(SqlStorageValue::String(revision)) = columns.pop() else {
            return Err(row_error());
        };
        let revision = revision.parse::<i64>().map_err(|_| row_error())?;
        if revision <= 0 {
            return Err(row_error());
        }
        let value = match columns.pop() {
            Some(SqlStorageValue::Null) => None,
            Some(SqlStorageValue::Blob(bytes)) => Some(bytes),
            _ => return Err(row_error()),
        };
        Ok(Row { value, revision })
    }

    fn version(&self, key: ScopedKey, revision: i64) -> Version {
        Version::from_backend(DurableVersion {
            identity: Arc::clone(&self.identity),
            key,
            revision,
        })
    }

    fn replace(
        &self,
        key: ScopedKey,
        expected: &Version,
        value: Option<Vec<u8>>,
    ) -> Result<ConditionalOutcome, StorageError> {
        let revision = expected.downcast_ref::<DurableVersion>().and_then(|token| {
            admitted_revision(
                Arc::ptr_eq(&token.identity, &self.identity),
                token.key.scope() == key.scope(),
                token.key.key() == key.key(),
                token.revision,
            )
        });
        if let Some(revision) = revision {
            // The SQL integer is exact up to i64::MAX. Binding the token
            // as decimal text avoids rounding in the JS Number FFI.
            let mut bindings = vec![value.into()];
            bindings.extend(key_bindings(&key));
            bindings.push(revision.to_string().into());
            if self.query(REPLACE_IF_VERSION, bindings)?.is_some() {
                return Ok(ConditionalOutcome::Applied);
            }
        }
        // There is no await or asynchronous I/O between the attempted
        // conditional write and this mismatch read inside the object.
        let row = self.row(&key)?;
        Ok(ConditionalOutcome::Changed {
            current: row.value.map(|value| (value, self.version(key, row.revision))),
        })
    }
}

fn key_bindings(key: &ScopedKey) -> Vec<SqlStorageValue> {
    vec![key.scope().as_str().into(), key.key().into()]
}

fn backend_error(message: &'static str) -> StorageError {
    // Don't put arbitrary JS backend text, input keys, or payloads into
    // StorageError. The operation failed; no success or retry is implied.
    StorageError::Backend(Box::new(io::Error::other(message)))
}

impl KvStorage for DurableObjectSqliteStorage {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        VersionedStorage::capabilities(self)
    }

    fn get(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Option<Vec<u8>>, Self::Error>> {
        let (this, key) = (self.clone(), key.clone());
        Box::pin(async move { Ok(this.row(&key)?.value) })
    }

    fn put(&self, key: ScopedKey, value: Vec<u8>) -> BoxFuture<'static, Result<(), Self::Error>> {
        let this = self.clone();
        Box::pin(async move {
            let mut bindings = key_bindings(&key);
            bindings.push(value.into());
            this.query(PUT, bindings)?;
            Ok(())
        })
    }

    fn remove(&self, key: &ScopedKey) -> BoxFuture<'static, Result<(), Self::Error>> {
        let (this, key) = (self.clone(), key.clone());
        Box::pin(async move {
            this.query(REMOVE, key_bindings(&key))?;
            Ok(())
        })
    }
}

impl VersionedStorage for DurableObjectSqliteStorage {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        Capabilities { versioned_cas: true, leases: false, transactions: false }
    }

    fn observe(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Observed, Self::Error>> {
        let (this, key) = (self.clone(), key.clone());
        Box::pin(async move {
            let row = this.row(&key)?;
            let version = this.version(key, row.revision);
            Ok(match row.value {
                Some(value) => Observed::Present { value, version },
                None => Observed::Absent { version },
            })
        })
    }

    fn insert_if_absent(
        &self,
        key: ScopedKey,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<InsertOutcome, Self::Error>> {
        let this = self.clone();
        Box::pin(async move {
            let mut bindings = key_bindings(&key);
            bindings.push(value.into());
            if this.query(INSERT_IF_ABSENT, bindings)?.is_some() {
                return Ok(InsertOutcome::Inserted);
            }
            let row = this.row(&key)?;
            let value = row.value.ok_or_else(|| backend_error("missing SQLite insert winner"))?;
            Ok(InsertOutcome::Existing { value, version: this.version(key, row.revision) })
        })
    }

    fn replace_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, Self::Error>> {
        let (this, key) = (self.clone(), key.clone());
        Box::pin(async move { this.replace(key, &expected, Some(value)) })
    }

    fn remove_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, Self::Error>> {
        let (this, key) = (self.clone(), key.clone());
        Box::pin(async move { this.replace(key, &expected, None) })
    }
}
