//! Regression tests for `Dialogue` storage-error semantics (audit RUN-02).

use std::{
    future::Future,
    ops::ControlFlow,
    pin::Pin,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
};

use teloxide::{
    dispatching::{
        dialogue::{enter, GetChatId, Storage},
        DpHandlerDescription,
    },
    dptree,
    types::ChatId,
};

type BoxFut<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// A dialogue state whose `Default` produces a different value on every call,
/// modelling a nondeterministic default (e.g. one containing a fresh UUID).
#[derive(Clone, Debug, PartialEq)]
struct State(u64);

static NEXT_DEFAULT: AtomicU64 = AtomicU64::new(0);

impl Default for State {
    fn default() -> Self {
        State(NEXT_DEFAULT.fetch_add(1, Ordering::Relaxed))
    }
}

#[derive(Debug)]
struct FakeError;

/// A storage whose failures are toggled per test.
#[derive(Default)]
struct FakeStorage {
    fail_get: AtomicBool,
    fail_update: AtomicBool,
    stored: Mutex<Option<State>>,
}

impl FakeStorage {
    fn stored(&self) -> Option<State> {
        self.stored.lock().unwrap().clone()
    }
}

impl Storage<State> for FakeStorage {
    type Error = FakeError;

    fn remove_dialogue(self: Arc<Self>, _chat_id: ChatId) -> BoxFut<Result<(), Self::Error>> {
        Box::pin(async move { Ok(()) })
    }

    fn update_dialogue(
        self: Arc<Self>,
        _chat_id: ChatId,
        dialogue: State,
    ) -> BoxFut<Result<(), Self::Error>> {
        Box::pin(async move {
            if self.fail_update.load(Ordering::Relaxed) {
                return Err(FakeError);
            }
            *self.stored.lock().unwrap() = Some(dialogue);
            Ok(())
        })
    }

    fn get_dialogue(
        self: Arc<Self>,
        _chat_id: ChatId,
    ) -> BoxFut<Result<Option<State>, Self::Error>> {
        Box::pin(async move {
            if self.fail_get.load(Ordering::Relaxed) {
                return Err(FakeError);
            }
            Ok(self.stored())
        })
    }
}

#[derive(Clone)]
struct Upd(ChatId);

impl GetChatId for Upd {
    fn chat_id(&self) -> Option<ChatId> {
        Some(self.0)
    }
}

const ENV: &str = "TELOXIDE_DIALOGUE_BEHAVIOUR";

/// Sets `TELOXIDE_DIALOGUE_BEHAVIOUR` for the duration of a test and restores
/// the previous value (present or absent) on drop, so the process-global
/// environment is not leaked to unrelated tests. The `enter` branch selection
/// itself is covered without any env mutation by the pure `behaviour_on_error`
/// unit test in `src/dispatching/dialogue.rs`; this integration test is
/// currently the only one touching the variable.
struct EnvVarGuard(Option<std::ffi::OsString>);

impl EnvVarGuard {
    /// Creates the guard and sets the variable; `None` removes it.
    fn set(value: Option<&str>) -> Self {
        let previous = std::env::var_os(ENV);
        match value {
            Some(v) => std::env::set_var(ENV, v),
            None => std::env::remove_var(ENV),
        }
        Self(previous)
    }
}

impl Drop for EnvVarGuard {
    fn drop(&mut self) {
        match &self.0 {
            Some(v) => std::env::set_var(ENV, v),
            None => std::env::remove_var(ENV),
        }
    }
}

/// Builds the [`enter`] handler with an endpoint that records the state it was
/// invoked with; `None` means the update was dropped.
type Seen = Arc<Mutex<Option<State>>>;

fn enter_handler(seen: Seen) -> dptree::Handler<'static, (), DpHandlerDescription> {
    enter::<Upd, FakeStorage, State, ()>().endpoint(move |state: State| {
        let seen = seen.clone();
        async move {
            *seen.lock().unwrap() = Some(state);
        }
    })
}

async fn dispatch_enter(
    storage: Arc<FakeStorage>,
    seen: Seen,
) -> ControlFlow<(), dptree::di::DependencyMap> {
    enter_handler(seen).dispatch(dptree::deps![Upd(ChatId(42)), storage]).await
}

/// RUN-02: pins the actual behaviour of [`enter`] when `get_or_default` fails,
/// for every value of `TELOXIDE_DIALOGUE_BEHAVIOUR`.
#[tokio::test]
async fn enter_dialogue_behaviour_on_storage_error() {
    // The test mutates the process-global env variable: restore the previous
    // value on exit.
    let _env = EnvVarGuard::set(None);

    // 1. Unset env (the default) and 2. "panic": the error is logged and the
    // update is dropped -- the handler does not run.
    for value in [None, Some("panic")] {
        match value {
            Some(v) => std::env::set_var(ENV, v),
            None => std::env::remove_var(ENV),
        }
        let storage =
            Arc::new(FakeStorage { fail_get: AtomicBool::new(true), ..Default::default() });
        let seen: Seen = Arc::default();
        let result = dispatch_enter(storage, seen.clone()).await;
        assert!(result.is_continue(), "env {value:?}: the handler must not run");
        assert!(seen.lock().unwrap().is_none(), "env {value:?}: the update must be dropped");
    }

    // 3. "default" with a recoverable error: a fresh default is stored and the
    // same value is passed to the handler.
    std::env::set_var(ENV, "default");
    let storage = Arc::new(FakeStorage { fail_get: AtomicBool::new(true), ..Default::default() });
    let seen: Seen = Arc::default();
    let result = dispatch_enter(storage.clone(), seen.clone()).await;
    assert!(result.is_break(), "env default: the handler must run");
    let passed = seen.lock().unwrap().clone().expect("the handler must see a state");
    assert_eq!(passed, storage.stored().expect("the default must be stored"));

    // 4. "default" with an unrecoverable error (both get and update fail): the
    // failure is swallowed and the update is dropped.
    let storage = Arc::new(FakeStorage {
        fail_get: AtomicBool::new(true),
        fail_update: AtomicBool::new(true),
        ..Default::default()
    });
    let seen: Seen = Arc::default();
    let result = dispatch_enter(storage, seen.clone()).await;
    assert!(result.is_continue(), "env default: the handler must not run");
    assert!(seen.lock().unwrap().is_none(), "env default: the update must be dropped");

    // 5. Any other value panics. The panic is caught through a spawned task so
    // that the env variable can be restored afterwards.
    std::env::set_var(ENV, "bogus");
    let storage = Arc::new(FakeStorage { fail_get: AtomicBool::new(true), ..Default::default() });
    let handler = enter_handler(Arc::default());
    let joined =
        tokio::spawn(
            async move { handler.dispatch(dptree::deps![Upd(ChatId(42)), storage]).await },
        )
        .await;
    let err = joined.expect_err("env bogus: the handler must panic");
    assert!(err.is_panic(), "env bogus: expected a panic, got {err:?}");
}
