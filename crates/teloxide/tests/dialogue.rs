//! Regression tests for `Dialogue` storage-error semantics (audit RUN-02).
//!
//! The `TELOXIDE_DIALOGUE_BEHAVIOUR` scenarios are asserted in dedicated
//! child processes: the parent test re-invokes this test binary with
//! `--exact` and sets the environment variables only for the child. The
//! process-global environment of the main test process is never mutated, so
//! the scenarios stay isolated from other tests and threads.
//!
//! The harness fails closed: a child is only considered successful when it
//! prints the `SCENARIO-COMPLETED <name>` sentinel *after* all of its
//! assertions have passed. A misspelled or stale `--exact` filter would
//! otherwise run zero tests and still exit successfully.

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
        dialogue::{enter, Dialogue, GetChatId, Storage},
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
enum FakeError {
    Transport,
    Decode,
    #[allow(dead_code)] // Debug representation is the log-leak probe
    Marked(String),
}

/// A storage whose failures are toggled per test.
#[derive(Default)]
struct FakeStorage<D> {
    fail_get: AtomicBool,
    /// When set, `fail_get` reads report a decode/migration failure
    /// instead of a transport failure (#188 staged enter recovery).
    fail_get_decode: AtomicBool,
    /// When set, `fail_get` reads report a marker-carrying error whose
    /// Debug/Display embed a payload string that must never reach logs.
    fail_get_marker: AtomicBool,
    fail_update: AtomicBool,
    stored: Mutex<Option<D>>,
}

impl<D: Clone> FakeStorage<D> {
    fn stored(&self) -> Option<D> {
        self.stored.lock().unwrap().clone()
    }
}

impl<D: Clone + Send + 'static> Storage<D> for FakeStorage<D> {
    type Error = FakeError;

    fn remove_dialogue(self: Arc<Self>, _chat_id: ChatId) -> BoxFut<Result<(), Self::Error>> {
        Box::pin(async move { Ok(()) })
    }

    fn update_dialogue(
        self: Arc<Self>,
        _chat_id: ChatId,
        dialogue: D,
    ) -> BoxFut<Result<(), Self::Error>> {
        Box::pin(async move {
            if self.fail_update.load(Ordering::Relaxed) {
                return Err(FakeError::Transport);
            }
            *self.stored.lock().unwrap() = Some(dialogue);
            Ok(())
        })
    }

    fn is_decode_error(&self, error: &Self::Error) -> bool {
        matches!(error, FakeError::Decode)
    }

    fn get_dialogue(self: Arc<Self>, _chat_id: ChatId) -> BoxFut<Result<Option<D>, Self::Error>> {
        Box::pin(async move {
            if self.fail_get_marker.load(Ordering::Relaxed) {
                return Err(FakeError::Marked("MARKER-PAYLOAD".to_owned()));
            }
            if self.fail_get.load(Ordering::Relaxed) {
                return Err(if self.fail_get_decode.load(Ordering::Relaxed) {
                    FakeError::Decode
                } else {
                    FakeError::Transport
                });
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

/// Selects the scenario asserted by [`child_env_scenario`].
const SCENARIO: &str = "TELOXIDE_DIALOGUE_TEST_SCENARIO";

/// Marks a process spawned by [`enter_dialogue_behaviour_on_storage_error`].
/// A direct harness invocation of [`child_env_scenario`] (e.g. a plain
/// `cargo test` run) sees no marker and returns immediately instead of
/// touching the environment.
const CHILD: &str = "TELOXIDE_DIALOGUE_TEST_CHILD";

/// Builds the [`enter`] handler with an endpoint that records the state it was
/// invoked with; `None` means the update was dropped.
type Seen<D> = Arc<Mutex<Option<D>>>;

fn enter_handler<D>(seen: Seen<D>) -> dptree::Handler<'static, (), DpHandlerDescription>
where
    D: Default + Clone + Send + Sync + 'static,
{
    enter::<Upd, FakeStorage<D>, D, ()>().endpoint(move |state: D| {
        let seen = seen.clone();
        async move {
            *seen.lock().unwrap() = Some(state);
        }
    })
}

async fn dispatch_enter<D>(
    storage: Arc<FakeStorage<D>>,
    seen: Seen<D>,
) -> ControlFlow<(), dptree::di::DependencyMap>
where
    D: Default + Clone + Send + Sync + 'static,
{
    enter_handler(seen).dispatch(dptree::deps![Upd(ChatId(42)), storage]).await
}

/// Runs the single scenario child with `TELOXIDE_DIALOGUE_BEHAVIOUR` set to
/// `value` (removed when `None`). Fails closed: the child must print its
/// completion sentinel, otherwise the scenario did not execute (e.g. a stale
/// or misspelled `--exact` filter silently runs zero tests yet exits with
/// success).
fn run_scenario(scenario: &str, value: Option<&str>) {
    let exe = std::env::current_exe().expect("failed to resolve the test binary");
    let mut cmd = Command::new(exe);
    cmd.args(["--exact", "child_env_scenario", "--nocapture"])
        .env(CHILD, "1")
        .env(SCENARIO, scenario);
    match value {
        Some(v) => cmd.env(ENV, v),
        None => cmd.env_remove(ENV),
    };
    let out = cmd.output().expect("failed to spawn the scenario child");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let sentinel = format!("SCENARIO-COMPLETED {scenario}");
    assert!(
        out.status.success() && stdout.contains(&sentinel),
        "scenario {scenario} (env {value:?}) did not complete: status \
         {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        out.status.code(),
    );
}

/// The single RUN-02 scenario runner (child process). The scenario is selected
/// by `TELOXIDE_DIALOGUE_TEST_SCENARIO`; the completion sentinel is printed as
/// the last action, only after every assertion has passed, so the parent can
/// fail closed on a scenario that did not execute.
/// Capturing logger installed only inside marker-log child processes
/// (#188): records rendered log lines so the scenario can assert stage
/// diagnostics are present and error payloads are absent.
struct CaptureLogger {
    lines: std::sync::Mutex<Vec<String>>,
}

impl log::Log for CaptureLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Error
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            self.lines.lock().unwrap().push(format!("{}", record.args()));
        }
    }

    fn flush(&self) {}
}

static CAPTURE: CaptureLogger = CaptureLogger { lines: Mutex::new(Vec::new()) };

fn captured_lines() -> Vec<String> {
    CAPTURE.lines.lock().unwrap().clone()
}

#[tokio::test]
async fn child_env_scenario() {
    if !in_child_process() {
        return;
    }
    let scenario = std::env::var(SCENARIO).expect("the scenario name must be set");
    match scenario.as_str() {
        // Unset env: the error is logged and the update is dropped; the
        // handler does not run.
        "unset" => {
            assert!(std::env::var(ENV).is_err(), "the variable must be unset");
            let storage = Arc::new(FakeStorage::<State> {
                fail_get: AtomicBool::new(true),
                ..Default::default()
            });
            let seen: Seen<State> = Arc::default();
            let result = dispatch_enter(storage, seen.clone()).await;
            assert!(result.is_continue(), "the handler must not run");
            assert!(seen.lock().unwrap().is_none(), "the update must be dropped");
        }
        // `panic` (a legacy name) behaves like an unset variable — log and
        // drop.
        "panic_value" => {
            assert_eq!(std::env::var(ENV).ok().as_deref(), Some("panic"));
            let storage = Arc::new(FakeStorage::<State> {
                fail_get: AtomicBool::new(true),
                ..Default::default()
            });
            let seen: Seen<State> = Arc::default();
            let result = dispatch_enter(storage, seen.clone()).await;
            assert!(result.is_continue(), "the handler must not run");
            assert!(seen.lock().unwrap().is_none(), "the update must be dropped");
        }
        // `default` with a decode read error (#188 revised slice): no
        // blind reset in this slice — the corrupt stored value is
        // preserved, the handler does not run, and no default is
        // constructed or written. Safe conditional recovery is a
        // follow-up needing a conditional-write storage primitive.
        "default_decode_no_reset" => {
            assert_eq!(std::env::var(ENV).ok().as_deref(), Some("default"));
            let storage = Arc::new(FakeStorage::<State> {
                fail_get: AtomicBool::new(true),
                fail_get_decode: AtomicBool::new(true),
                stored: Mutex::new(Some(State(123))),
                ..Default::default()
            });
            let seen: Seen<State> = Arc::default();
            let defaults_before = NEXT_DEFAULT.load(Ordering::Relaxed);
            let result = dispatch_enter(storage.clone(), seen.clone()).await;
            assert!(result.is_continue(), "the handler must not run");
            assert!(seen.lock().unwrap().is_none(), "the update must be dropped");
            assert_eq!(
                NEXT_DEFAULT.load(Ordering::Relaxed) - defaults_before,
                1,
                "exactly one fresh candidate is constructed for the recovery attempt"
            );
            assert_eq!(
                storage.stored(),
                Some(State(123)),
                "decode failure must not overwrite the stored value in this slice"
            );
        }
        // `default` with a transport read error: in this slice no write
        // is attempted at all, and the update is dropped.
        "default_unrecoverable" => {
            assert_eq!(std::env::var(ENV).ok().as_deref(), Some("default"));
            let storage = Arc::new(FakeStorage::<State> {
                fail_get: AtomicBool::new(true),
                fail_update: AtomicBool::new(true),
                ..Default::default()
            });
            let seen: Seen<State> = Arc::default();
            let result = dispatch_enter(storage, seen.clone()).await;
            assert!(result.is_continue(), "the handler must not run");
            assert!(seen.lock().unwrap().is_none(), "the update must be dropped");
        }
        // Redaction through the real `enter` log path (#188): a marker
        // error whose Debug embeds a payload string must produce a
        // stage-labelled diagnostic without the marker reaching logs.
        "default_marker_log" => {
            assert_eq!(std::env::var(ENV).ok().as_deref(), Some("default"));
            log::set_logger(&CAPTURE).expect("marker scenario installs the logger once");
            log::set_max_level(log::LevelFilter::Error);
            let storage = Arc::new(FakeStorage::<State> {
                fail_get: AtomicBool::new(true),
                fail_get_marker: AtomicBool::new(true),
                stored: Mutex::new(Some(State(5))),
                ..Default::default()
            });
            let seen: Seen<State> = Arc::default();
            let result = dispatch_enter(storage.clone(), seen.clone()).await;
            assert!(result.is_continue(), "the handler must not run");
            let logs = captured_lines().join("\n");
            assert!(logs.contains("dialogue read"), "stage diagnostic missing: {logs}");
            assert!(!logs.contains("MARKER-PAYLOAD"), "error payload leaked into logs: {logs}");
            assert_eq!(storage.stored(), Some(State(5)));
        }
        // Any other value panics; the panic is caught through a spawned task
        // inside the child.
        "bogus" => {
            assert_eq!(std::env::var(ENV).ok().as_deref(), Some("bogus"));
            let storage = Arc::new(FakeStorage::<State> {
                fail_get: AtomicBool::new(true),
                ..Default::default()
            });
            let handler = enter_handler::<State>(Arc::default());
            let joined = tokio::spawn(async move {
                handler.dispatch(dptree::deps![Upd(ChatId(42)), storage]).await
            })
            .await;
            let err = joined.expect_err("the handler must panic");
            assert!(err.is_panic(), "expected a panic, got {err:?}");
        }
        other => panic!("unknown scenario {other}"),
    }
    println!("SCENARIO-COMPLETED {scenario}");
}

/// Returns `true` only inside a scenario child process; a direct harness run
/// of [`child_env_scenario`] is a no-op.
fn in_child_process() -> bool {
    std::env::var_os(CHILD).is_some()
}

/// RUN-02: pins the actual behaviour of [`enter`] when `get_or_default` fails,
/// for every value of `TELOXIDE_DIALOGUE_BEHAVIOUR`. Each scenario runs in an
/// isolated child process, so the environment of this process is never
/// mutated.
#[test]
fn enter_dialogue_behaviour_on_storage_error() {
    run_scenario("unset", None);
    run_scenario("panic_value", Some("panic"));
    run_scenario("default_decode_no_reset", Some("default"));
    run_scenario("default_marker_log", Some("default"));
    run_scenario("default_unrecoverable", Some("default"));
    run_scenario("bogus", Some("bogus"));
}

/// RUN-06: on an empty storage, `enter` must pass to the handler a value
/// semantically equal to the one it stored, even for nondeterministic defaults.
#[tokio::test]
async fn enter_returns_the_stored_default_on_a_miss() {
    let storage = Arc::new(FakeStorage::<State>::default());
    let seen: Seen<State> = Arc::default();

    let result = dispatch_enter(storage.clone(), seen.clone()).await;
    assert!(result.is_break(), "the handler must receive the new dialogue");

    let returned = seen.lock().unwrap().clone().expect("the handler must see a state");
    let stored = storage.stored().expect("default dialogue must be stored");
    let read_back = Dialogue::new(storage, ChatId(42))
        .get()
        .await
        .unwrap()
        .expect("default dialogue must be readable");

    assert_eq!(returned, stored);
    assert_eq!(read_back, returned, "the handler's default must be stored");
}

/// A dialogue state with a per-type default counter, used only by the
/// single-default regression below.
#[derive(Clone, Debug, PartialEq)]
struct Counted(u64);

static COUNTED_DEFAULTS: AtomicU64 = AtomicU64::new(0);

impl Default for Counted {
    fn default() -> Self {
        Self(COUNTED_DEFAULTS.fetch_add(1, Ordering::Relaxed) + 1)
    }
}

/// RUN-06: `enter` constructs exactly one default on a miss and passes that
/// same value to the handler after storing it.
#[tokio::test]
async fn enter_constructs_exactly_one_default_on_a_miss() {
    COUNTED_DEFAULTS.store(0, Ordering::Relaxed);
    let storage = Arc::new(FakeStorage::<Counted>::default());
    let seen: Seen<Counted> = Arc::default();

    let result = dispatch_enter(storage.clone(), seen.clone()).await;
    assert!(result.is_break(), "the handler must receive the new dialogue");
    assert_eq!(
        COUNTED_DEFAULTS.load(Ordering::Relaxed),
        1,
        "the handler initialization must construct exactly one default"
    );

    let passed = seen.lock().unwrap().clone().expect("the handler must see a state");
    assert_eq!(passed, Counted(1));
    assert_eq!(passed, storage.stored().expect("the default must be stored"));
}

/// RUN-06 (green): a write error while storing the default must be returned to
/// the caller.
#[tokio::test]
async fn get_or_default_propagates_write_errors() {
    let storage =
        Arc::new(FakeStorage::<State> { fail_update: AtomicBool::new(true), ..Default::default() });
    let dialogue = Dialogue::new(storage.clone(), ChatId(42));

    assert!(dialogue.get_or_default().await.is_err());
    assert!(storage.stored().is_none());
}

/// A dialogue type whose `Default` panics: if `get_or_default` constructed a
/// default while a dialogue already exists, this test panics instead of
/// passing.
#[derive(Clone, Debug, PartialEq)]
struct MustNotDefault(u8);

impl Default for MustNotDefault {
    fn default() -> Self {
        panic!("get_or_default must not construct a default when the dialogue exists");
    }
}

/// RUN-06 (review round 2): `get_or_default` is lazy — when the storage
/// already holds a dialogue, `D::default()` must not be constructed at all and
/// the stored value is returned.
#[tokio::test]
async fn get_or_default_does_not_construct_default_when_dialogue_exists() {
    let existing = MustNotDefault(7);
    let storage = Arc::new(FakeStorage {
        stored: Mutex::new(Some(existing.clone())),
        ..FakeStorage::<MustNotDefault>::default()
    });
    let dialogue = Dialogue::new(storage.clone(), ChatId(42));

    assert_eq!(dialogue.get_or_default().await.unwrap(), existing);
    assert_eq!(storage.stored(), Some(existing));
}

/// A dialogue state whose `Default` is nondeterministic (per-instance
/// counter), used only by the `get_or_default` regression below.
#[derive(Clone, Debug, PartialEq)]
struct CountedGetOrDefault(u64);

static COUNTED_GET_OR_DEFAULTS: AtomicU64 = AtomicU64::new(0);

impl Default for CountedGetOrDefault {
    fn default() -> Self {
        Self(COUNTED_GET_OR_DEFAULTS.fetch_add(1, Ordering::Relaxed) + 1)
    }
}

/// Audit B5-D10: public `get_or_default` must return the value it stored,
/// even when `D::default()` is nondeterministic. Before the fix it stored
/// one `D::default()` and returned a separately constructed second one.
#[tokio::test]
async fn get_or_default_returns_the_stored_default_on_a_miss() {
    COUNTED_GET_OR_DEFAULTS.store(0, Ordering::Relaxed);
    let storage = Arc::new(FakeStorage::<CountedGetOrDefault>::default());
    let dialogue = Dialogue::new(storage.clone(), ChatId(42));

    let returned = dialogue.get_or_default().await.unwrap();
    let stored = storage.stored().expect("default dialogue must be stored");

    assert_eq!(returned, stored, "returned value must be the stored value");
    assert_eq!(
        COUNTED_GET_OR_DEFAULTS.load(Ordering::Relaxed),
        1,
        "exactly one default must be constructed"
    );
}

/// RUN-06: `enter` is lazy on a hit — the stored dialogue reaches the handler
/// without constructing a default.
#[tokio::test]
async fn enter_does_not_construct_default_when_dialogue_exists() {
    let existing = MustNotDefault(7);
    let storage = Arc::new(FakeStorage {
        stored: Mutex::new(Some(existing.clone())),
        ..FakeStorage::<MustNotDefault>::default()
    });
    let seen: Seen<MustNotDefault> = Arc::default();

    let result = dispatch_enter(storage.clone(), seen.clone()).await;
    assert!(result.is_break(), "the handler must receive the stored dialogue");
    assert_eq!(seen.lock().unwrap().as_ref(), Some(&existing));
    assert_eq!(storage.stored(), Some(existing));
}
