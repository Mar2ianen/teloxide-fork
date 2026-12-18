//! Plain WASM control: exercise Storage V2, optionally with auth storage.

use std::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
    time::Duration,
};

#[cfg(feature = "auth")]
use teloxide_auth::{OAuthConfig, OAuthError, OAuthServer};
use teloxide_storage::v2::{
    Capabilities, ConditionalOutcome, InMemKvStorage, KvStorage, LeaseStorage, Observed, Scope,
    ScopedKey, StorageError, Transaction, TransactionalStorage, VersionedStorage,
};

#[cfg(feature = "auth")]
#[no_mangle]
pub extern "C" fn auth_scopes_probe() -> u32 {
    let normalized = teloxide_auth::normalize_scopes("send read send");
    u32::from(
        normalized == "read send"
            && teloxide_auth::scope_allows(&normalized, "send")
            && !teloxide_auth::scope_allows(&normalized, "admin"),
    )
}

fn immediate<F: Future>(future: F) -> F::Output {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("in-memory fixture unexpectedly required an executor"),
    }
}

#[no_mangle]
pub extern "C" fn storage_v2_probe() -> u32 {
    let store = InMemKvStorage::new();
    let scope = Scope::new("probe").unwrap();
    let key = ScopedKey::new(scope.clone(), "bytes").unwrap();
    immediate(store.put(key.clone(), vec![0, 255])).unwrap();
    let Observed::Present { value, version } = immediate(store.observe(&key)).unwrap() else {
        return 0;
    };
    let changed = immediate(store.replace_if_version(&key, version.clone(), vec![128])).unwrap();
    let stale = immediate(store.replace_if_version(&key, version, vec![1])).unwrap();
    u32::from(
        value == [0, 255]
            && matches!(changed, ConditionalOutcome::Applied)
            && matches!(stale, ConditionalOutcome::Changed { .. })
            && immediate(store.get(&key)).unwrap() == Some(vec![128]),
    )
}

#[no_mangle]
pub extern "C" fn storage_lease_probe() -> u32 {
    let store = InMemKvStorage::new();
    let key = ScopedKey::new(Scope::new("probe").unwrap(), "lease").unwrap();
    let tx = immediate(store.begin()).unwrap();
    // Try the operations before reading capabilities: the old head traps here.
    assert!(matches!(
        immediate(store.acquire(key.clone(), Duration::from_secs(1))),
        Err(StorageError::Unsupported(_))
    ));
    assert!(matches!(
        immediate(tx.acquire(key.clone(), Duration::from_secs(1))),
        Err(StorageError::Unsupported(_))
    ));
    let caps = Capabilities { versioned_cas: true, leases: false, transactions: true };
    assert_eq!(KvStorage::capabilities(&*store), caps);
    assert_eq!(VersionedStorage::capabilities(&*store), caps);
    assert_eq!(LeaseStorage::capabilities(&*store), caps);
    assert_eq!(TransactionalStorage::capabilities(&*store), caps);
    let caps = Capabilities { transactions: false, ..caps };
    assert_eq!(KvStorage::capabilities(&tx), caps);
    assert_eq!(VersionedStorage::capabilities(&tx), caps);
    assert_eq!(LeaseStorage::capabilities(&tx), caps);
    immediate(tx.put(key.clone(), vec![37])).unwrap();
    immediate(tx.commit()).unwrap();
    assert_eq!(immediate(store.get(&key)).unwrap(), Some(vec![37]));
    // No safe Lease can be acquired on this target. renew/release share
    // acquire's guard.
    1
}

#[cfg(feature = "auth")]
#[no_mangle]
pub extern "C" fn auth_storage_probe() -> u32 {
    let auth = OAuthServer::new(
        InMemKvStorage::new(),
        Scope::new("probe").unwrap(),
        OAuthConfig {
            issuer: "https://portable.invalid".to_owned(),
            supported_scopes: vec!["read".to_owned()],
            ..OAuthConfig::default()
        },
    );
    let absent = immediate(auth.validate_access("missing", Some("read"), None, 1));
    u32::from(matches!(absent, Err(OAuthError::InvalidGrant)))
}
