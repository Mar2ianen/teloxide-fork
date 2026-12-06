//! Regression tests for `Dialogue` storage-error semantics (audit RUN-02).
//!
//! The `TELOXIDE_DIALOGUE_BEHAVIOUR` scenarios are asserted in dedicated
//! child processes: the parent test re-invokes this test binary with
//! `--exact` and sets the environment variable only for the child. The
//! process-global environment of the main test process is never mutated, so
//! the scenarios stay isolated from other tests and threads.

use std::{
    future::Future,
    ops::ControlFlow,
    pin::Pin,
    process::Command,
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

/// Marks a process spawned by [`enter_dialogue_behaviour_on_storage_error`].
/// A `child_*` test executed directly by the harness (e.g. a plain
/// `cargo test` run) sees no marker and returns immediately instead of
/// touching the environment.
const CHILD: &str = "TELOXIDE_DIALOGUE_TEST_CHILD";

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

/// Returns `true` only inside a scenario child process; a direct harness run
/// of a `child_*` test is a no-op.
fn in_child_process() -> bool {
    std::env::var_os(CHILD).is_some()
}

/// Runs `child` in a fresh process with `TELOXIDE_DIALOGUE_BEHAVIOUR` set to
/// `value` (removed when `None`); the child asserts the scenario and its
/// non-zero exit fails this assertion.
fn run_child(child: &str, value: Option<&str>) {
    let exe = std::env::current_exe().expect("failed to resolve the test binary");
    let mut cmd = Command::new(exe);
    cmd.args(["--exact", child, "--nocapture"]).env(CHILD, "1");
    match value {
        Some(v) => cmd.env(ENV, v),
        None => cmd.env_remove(ENV),
    };
    let out = cmd.output().expect("failed to spawn the scenario child");
    assert!(
        out.status.success(),
        "scenario {child} (env {value:?}) failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// RUN-02 scenario (child process): unset env — the error is logged and the
/// update is dropped; the handler does not run.
#[tokio::test]
async fn child_env_unset() {
    if !in_child_process() {
        return;
    }
    assert!(std::env::var(ENV).is_err(), "the variable must be unset");

    let storage = Arc::new(FakeStorage { fail_get: AtomicBool::new(true), ..Default::default() });
    let seen: Seen = Arc::default();
    let result = dispatch_enter(storage, seen.clone()).await;
    assert!(result.is_continue(), "the handler must not run");
    assert!(seen.lock().unwrap().is_none(), "the update must be dropped");
}

/// RUN-02 scenario (child process): `panic` (a legacy name) behaves like an
/// unset variable — log and drop.
#[tokio::test]
async fn child_env_panic_value() {
    if !in_child_process() {
        return;
    }
    assert_eq!(std::env::var(ENV).ok().as_deref(), Some("panic"));

    let storage = Arc::new(FakeStorage { fail_get: AtomicBool::new(true), ..Default::default() });
    let seen: Seen = Arc::default();
    let result = dispatch_enter(storage, seen.clone()).await;
    assert!(result.is_continue(), "the handler must not run");
    assert!(seen.lock().unwrap().is_none(), "the update must be dropped");
}

/// RUN-02 scenario (child process): `default` with a recoverable read error —
/// a fresh default is stored and the same value is passed to the handler.
#[tokio::test]
async fn child_env_default_recoverable() {
    if !in_child_process() {
        return;
    }
    assert_eq!(std::env::var(ENV).ok().as_deref(), Some("default"));

    let storage = Arc::new(FakeStorage { fail_get: AtomicBool::new(true), ..Default::default() });
    let seen: Seen = Arc::default();
    let result = dispatch_enter(storage.clone(), seen.clone()).await;
    assert!(result.is_break(), "the handler must run");
    let passed = seen.lock().unwrap().clone().expect("the handler must see a state");
    assert_eq!(passed, storage.stored().expect("the default must be stored"));
}

/// RUN-02 scenario (child process): `default` with an unrecoverable error
/// (both read and write fail) — the failure is swallowed and the update is
/// dropped.
#[tokio::test]
async fn child_env_default_unrecoverable() {
    if !in_child_process() {
        return;
    }
    assert_eq!(std::env::var(ENV).ok().as_deref(), Some("default"));

    let storage = Arc::new(FakeStorage {
        fail_get: AtomicBool::new(true),
        fail_update: AtomicBool::new(true),
        ..Default::default()
    });
    let seen: Seen = Arc::default();
    let result = dispatch_enter(storage, seen.clone()).await;
    assert!(result.is_continue(), "the handler must not run");
    assert!(seen.lock().unwrap().is_none(), "the update must be dropped");
}

/// RUN-02 scenario (child process): any other value panics; the panic is
/// caught through a spawned task inside the child.
#[tokio::test]
async fn child_env_bogus() {
    if !in_child_process() {
        return;
    }
    assert_eq!(std::env::var(ENV).ok().as_deref(), Some("bogus"));

    let storage = Arc::new(FakeStorage { fail_get: AtomicBool::new(true), ..Default::default() });
    let handler = enter_handler(Arc::default());
    let joined =
        tokio::spawn(
            async move { handler.dispatch(dptree::deps![Upd(ChatId(42)), storage]).await },
        )
        .await;
    let err = joined.expect_err("the handler must panic");
    assert!(err.is_panic(), "expected a panic, got {err:?}");
}

/// RUN-02: pins the actual behaviour of [`enter`] when `get_or_default` fails,
/// for every value of `TELOXIDE_DIALOGUE_BEHAVIOUR`. Each scenario runs in an
/// isolated child process, so the environment of this process is never
/// mutated.
#[test]
fn enter_dialogue_behaviour_on_storage_error() {
    run_child("child_env_unset", None);
    run_child("child_env_panic_value", Some("panic"));
    run_child("child_env_default_recoverable", Some("default"));
    run_child("child_env_default_unrecoverable", Some("default"));
    run_child("child_env_bogus", Some("bogus"));
}
