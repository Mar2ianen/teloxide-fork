//! Downstream fixture for Storage V2 + teloxide-auth.
//!
//! Consumes `teloxide-storage` and `teloxide-auth` from outside the
//! workspace: exercises V2 CAS/leases on InMem and SQLite backends, the
//! legacy dialogue facade through `teloxide`, and a full OAuth code flow
//! (register → authorize → exchange → refresh) over the InMem backend.

use std::sync::Arc;

use teloxide::dispatching::dialogue::{InMemStorage, SqliteStorage, Storage};
use teloxide::types::ChatId;
use teloxide_auth::oauth::{
    AuthorizeRequest, CodeExchangeRequest, OAuthConfig, OAuthServer, RefreshRequest,
    RegisterClientRequest,
};
use teloxide_auth::AuthenticatedIdentity;
use teloxide_storage::v2::{
    ConditionalOutcome, InMemKvStorage, InsertOutcome, KvStorage, LeaseStorage, Observed,
    Scope, ScopedKey, Transaction, TransactionalStorage, VersionedStorage,
};
use teloxide_storage::SqliteKvStorage;

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    legacy_dialogue_facade().await;
    v2_inmem_cas_and_lease().await;
    v2_sqlite_persistence().await;
    oauth_full_flow().await;
    statistics_storage_smoke().await;
    antispam_storage_smoke().await;
    println!("storage-v2 downstream fixture: OK");
}

/// teloxide-statistics stateful layer (D3 monorepo member) over
/// teloxide-storage V2: exactly-once ingestion + duplicate detection.
async fn statistics_storage_smoke() {
    use teloxide_statistics::storage::{DayBoundary, IngestOutcome, MessageEvent, StatsStore};

    let store = StatsStore::new(
        InMemKvStorage::new(),
        Scope::new("stats-fixture").unwrap(),
        DayBoundary { utc_offset_seconds: 0, day_start_seconds: 0 },
    );
    let event = MessageEvent {
        source_id: "7".to_string(),
        author_id: 42,
        unix_seconds: 1_700_000_100,
        eligible: true,
    };
    assert_eq!(store.ingest_message(&event).await.unwrap(), IngestOutcome::Applied);
    assert_eq!(store.ingest_message(&event).await.unwrap(), IngestOutcome::Duplicate);
}

/// teloxide-antispam reputation store (D3 monorepo member) over
/// teloxide-storage V2: observe then read back the decayed mean.
async fn antispam_storage_smoke() {
    use teloxide_antispam::storage::{ReputationConfig, ReputationStore};

    let store = ReputationStore::new(
        InMemKvStorage::new(),
        Scope::new("antispam-fixture").unwrap(),
        ReputationConfig {
            tau_micros: 3_600_000_000,
            minimum_effective_weight: 0.5,
            window_micros: 60_000_000,
            window_capacity: 4,
        },
    )
    .unwrap();
    store.observe_reputation("user-1", 1.0, 1.0, 1_700_000_100).await.unwrap();
    let value = store.reputation("user-1", 1_700_000_100).await.unwrap();
    assert!(value.is_some_and(|v| (v - 1.0).abs() < 1e-6), "unexpected reputation: {value:?}");
    assert_eq!(store.reputation("absent", 1_700_000_100).await.unwrap(), None);
}

async fn legacy_dialogue_facade() {
    let storage = InMemStorage::<i32>::new();
    storage.clone().update_dialogue(ChatId(1), 41).await.unwrap();
    assert_eq!(storage.get_dialogue(ChatId(1)).await.unwrap(), Some(41));

    let path = std::env::temp_dir().join(format!("v2-fixture-legacy-{}.sqlite", std::process::id()));
    let sqlite = SqliteStorage::open(&path.to_string_lossy(), teloxide::dispatching::dialogue::serializer::Json)
        .await
        .unwrap();
    sqlite.clone().update_dialogue(ChatId(2), 7).await.unwrap();
    assert_eq!(sqlite.clone().get_dialogue(ChatId(2)).await.unwrap(), Some(7));
    drop(sqlite);
    let _ = std::fs::remove_file(&path);
}

fn key(scope: &str, key: &str) -> ScopedKey {
    ScopedKey::new(Scope::new(scope).unwrap(), key).unwrap()
}

async fn v2_inmem_cas_and_lease() {
    let storage = InMemKvStorage::new();
    let k = key("fixture", "chat-1");
    assert!(matches!(
        storage.insert_if_absent(k.clone(), b"a".to_vec()).await.unwrap(),
        InsertOutcome::Inserted
    ));
    let Observed::Present { version, .. } = storage.observe(&k).await.unwrap() else {
        panic!("expected present");
    };
    let outcome = storage
        .replace_if_version(&k, version, b"b".to_vec())
        .await
        .unwrap();
    assert!(matches!(outcome, ConditionalOutcome::Applied));

    let lease = storage
        .acquire(key("fixture", "job-1"), std::time::Duration::from_secs(5))
        .await
        .unwrap()
        .unwrap();
    assert!(storage.acquire(key("fixture", "job-1"), std::time::Duration::from_secs(5)).await.unwrap().is_none());
    let tx = storage.begin().await.unwrap();
    tx.put(key("fixture", "chat-2"), b"tx".to_vec()).await.unwrap();
    assert_eq!(storage.get(&key("fixture", "chat-2")).await.unwrap(), None);
    tx.rollback().await.unwrap();
    assert!(storage.release(&lease).await.unwrap());
}

async fn v2_sqlite_persistence() {
    let path = std::env::temp_dir().join(format!("v2-fixture-sqlite-{}.sqlite", std::process::id()));
    let path = path.to_string_lossy().into_owned();
    let storage = SqliteKvStorage::open(&path).await.unwrap();
    let k = key("fixture", "chat-9");
    storage.put(k.clone(), b"persisted".to_vec()).await.unwrap();
    drop(storage);

    let reopened = SqliteKvStorage::open(&path).await.unwrap();
    assert_eq!(reopened.get(&k).await.unwrap().as_deref(), Some(b"persisted".as_slice()));
    drop(reopened);
    let _ = std::fs::remove_file(&path);
}

async fn oauth_full_flow() {
    let server = OAuthServer::new(
        InMemKvStorage::new(),
        Scope::new("oauth-fixture").unwrap(),
        OAuthConfig {
            issuer: "https://auth.example.com".to_owned(),
            supported_scopes: vec!["read".to_owned()],
            allow_public_clients: true,
            ..Default::default()
        },
    );
    let client = server
        .register_client(
            RegisterClientRequest {
                redirect_uris: vec!["https://app.example.com/cb".to_owned()],
                grant_types: vec!["authorization_code".to_owned(), "refresh_token".to_owned()],
                scopes: "read".to_owned(),
                confidential: false,
            },
            1_700_000_000,
        )
        .await
        .unwrap();
    let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    let challenge = {
        use base64::Engine as _;
        use sha2::{Digest, Sha256};
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
    };
    let identity = AuthenticatedIdentity {
        provider: "telegram-widget".to_owned(),
        subject: "42".to_owned(),
        display_name: Some("Ada".to_owned()),
        username: None,
        auth_time_unix: 1_700_000_000,
    };
    let code = server
        .authorize(
            AuthorizeRequest {
                client_id: client.client_id.clone(),
                redirect_uri: "https://app.example.com/cb".to_owned(),
                scope: "read".to_owned(),
                state: None,
                code_challenge: challenge,
                code_challenge_method: "S256".to_owned(),
                resource: Some("mcp".to_owned()),
            },
            &identity,
            1_700_000_010,
        )
        .await
        .unwrap();
    let pair = server
        .exchange_code(
            CodeExchangeRequest {
                code,
                redirect_uri: "https://app.example.com/cb".to_owned(),
                code_verifier: verifier.to_owned(),
                client_id: client.client_id.clone(),
                client_secret: None,
            },
            1_700_000_020,
        )
        .await
        .unwrap();
    let validated = server
        .validate_access(&pair.access_token, Some("read"), Some("mcp"), 1_700_000_030)
        .await
        .unwrap();
    assert_eq!(validated.principal.id.subject, "42");
    let pair2 = server
        .refresh(
            RefreshRequest {
                refresh_token: pair.refresh_token.unwrap(),
                client_id: client.client_id,
                client_secret: None,
            },
            1_700_000_040,
        )
        .await
        .unwrap();
    assert_ne!(pair2.access_token, pair.access_token);
    let _ = Arc::new(());
}
