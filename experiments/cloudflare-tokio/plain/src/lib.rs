//! Plain WASM control: exercise Storage V2 and auth storage with no Tokio or host calls.

use std::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};

use teloxide_auth::{OAuthConfig, OAuthError, OAuthServer};
use teloxide_storage::v2::{
    ConditionalOutcome, InMemKvStorage, KvStorage, Observed, Scope, ScopedKey, VersionedStorage,
};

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
    let auth = OAuthServer::new(
        store.clone(),
        scope,
        OAuthConfig {
            issuer: "https://portable.invalid".to_owned(),
            supported_scopes: vec!["read".to_owned()],
            ..OAuthConfig::default()
        },
    );
    let absent = immediate(auth.validate_access("missing", Some("read"), None, 1));
    u32::from(
        value == [0, 255]
            && matches!(changed, ConditionalOutcome::Applied)
            && matches!(stale, ConditionalOutcome::Changed { .. })
            && immediate(store.get(&key)).unwrap() == Some(vec![128])
            && matches!(absent, Err(OAuthError::InvalidGrant)),
    )
}
