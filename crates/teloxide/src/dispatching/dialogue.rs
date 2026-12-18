//! Support for user dialogues.
//!
//! The main type is (surprise!) [`Dialogue`]. Under the hood, it is just a
//! wrapper over [`Storage`] and a chat ID. All it does is provides convenient
//! method for manipulating the dialogue state. [`Storage`] is where all
//! dialogue states are stored; it can be either [`InMemStorage`], which is a
//! simple hash map from [`std::collections`], or an advanced database wrapper
//! such as `SqliteStorage` (with a SQLite storage feature enabled). In the
//! latter case, your dialogues are
//! _persistent_, meaning that you can safely restart your bot and all ongoing
//! dialogues will remain in the database -- this is a preferred method for
//! production bots.
//!
//! [`examples/dialogue.rs`] clearly demonstrates the typical usage of
//! dialogues. Your dialogue state can be represented as an enumeration:
//!
//! ```no_run
//! #[derive(Clone, Default)]
//! pub enum State {
//!     #[default]
//!     Start,
//!     ReceiveFullName,
//!     ReceiveAge {
//!         full_name: String,
//!     },
//!     ReceiveLocation {
//!         full_name: String,
//!         age: u8,
//!     },
//! }
//! ```
//!
//! Each state is associated with its respective handler: e.g., when a dialogue
//! state is `ReceiveAge`, `receive_age` is invoked:
//!
//! ```no_run
//! # use telorite::{dispatching::dialogue::InMemStorage, prelude::*};
//! # type MyDialogue = Dialogue<State, InMemStorage<State>>;
//! # type HandlerResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;
//! # #[derive(Clone, Debug)] enum State { ReceiveLocation { full_name: String, age: u8 } }
//! async fn receive_age(
//!     bot: Bot,
//!     dialogue: MyDialogue,
//!     full_name: String, // Available from `State::ReceiveAge`.
//!     msg: Message,
//! ) -> HandlerResult {
//!     match msg.text().map(|text| text.parse::<u8>()) {
//!         Some(Ok(age)) => {
//!             bot.send_message("What's your location?").chat_id(msg.chat.id).await?;
//!             dialogue.update(State::ReceiveLocation { full_name, age }).await?;
//!         }
//!         _ => {
//!             bot.send_message("Send me a number.").chat_id(msg.chat.id).await?;
//!         }
//!     }
//!
//!     Ok(())
//! }
//! ```
//!
//! Variant's fields are passed to state handlers as single arguments like
//! `full_name: String` or tuples in case of two or more variant parameters (see
//! below). Using [`Dialogue::update`], you can update the dialogue with a new
//! state, in our case -- `State::ReceiveLocation { full_name, age }`. To exit
//! the dialogue, just call [`Dialogue::exit`] and it will be removed from the
//! underlying storage:
//!
//! ```no_run
//! # use telorite::{dispatching::dialogue::InMemStorage, prelude::*};
//! # type MyDialogue = Dialogue<State, InMemStorage<State>>;
//! # type HandlerResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;
//! # #[derive(Clone, Debug)] enum State {}
//! async fn receive_location(
//!     bot: Bot,
//!     dialogue: MyDialogue,
//!     (full_name, age): (String, u8), // Available from `State::ReceiveLocation`.
//!     msg: Message,
//! ) -> HandlerResult {
//!     match msg.text() {
//!         Some(location) => {
//!             let message =
//!                 format!("Full name: {}\nAge: {}\nLocation: {}", full_name, age, location);
//!             bot.send_message(message).chat_id(msg.chat.id).await?;
//!             dialogue.exit().await?;
//!         }
//!         None => {
//!             bot.send_message("Send me a text message.").chat_id(msg.chat.id).await?;
//!         }
//!     }
//!
//!     Ok(())
//! }
//! ```
//!
//! [`examples/dialogue.rs`]: https://github.com/teloxide/teloxide/blob/master/crates/teloxide/examples/dialogue.rs

#[cfg(feature = "redis-storage")]
pub use self::{RedisStorage, RedisStorageError};

#[cfg(any(feature = "sqlite-storage-nativetls", feature = "sqlite-storage-rustls"))]
pub use self::{SqliteStorage, SqliteStorageError};

#[cfg(any(feature = "postgres-storage-nativetls", feature = "postgres-storage-rustls"))]
pub use self::{PostgresStorage, PostgresStorageError};

pub use get_chat_id::GetChatId;
pub use storage::*;

use dptree::Handler;
use teloxide_core::types::ChatId;

use std::{fmt::Debug, marker::PhantomData, sync::Arc};

use super::DpHandlerDescription;

mod get_chat_id;
mod get_or_default;
mod storage;

use get_or_default::fresh_policy;

const TELOXIDE_DIALOGUE_BEHAVIOUR: &str = "TELOXIDE_DIALOGUE_BEHAVIOUR";

/// What [`enter`] does when [`Dialogue::get_or_default`] fails.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum BehaviourOnError {
    /// `"default"`: store a fresh default dialogue and continue with it.
    Default,
    /// Unset, `"panic"` (a legacy name), or any invalid value: log the
    /// stage error and drop the update. Invalid values additionally warn
    /// about the unrecognized setting (see `behaviour_on_error`).
    LogAndSkip,
}

/// Pure decision core of the `TELOXIDE_DIALOGUE_BEHAVIOUR` lookup. `None`
/// covers both a missing variable and a variable that is not valid Unicode.
///
/// Formal boundary: the classifier is a total function over a finite literal
/// domain (`None`, `"default"`, `"panic"`, any other value), so it is
/// preserved at source level by the exhaustive truth-table unit test below
/// plus the subprocess integration test in `tests/dialogue.rs`; it is
/// deliberately kept out of the Lean extraction gate, whose domains do not
/// include string parsing — extracting it would import string-equality axioms
/// stronger than the property being verified.
fn behaviour_on_error(var: Option<&str>) -> BehaviourOnError {
    match var {
        Some("default") => BehaviourOnError::Default,
        None | Some("panic") => BehaviourOnError::LogAndSkip,
        Some(_) => {
            // A misspelled value must not panic the dispatcher on a
            // storage error path: warn and fall back to the unset
            // (log-and-skip) behavior, which also preserves possibly
            // undecodable stored rows untouched.
            log::warn!(
                "Unrecognized `TELOXIDE_DIALOGUE_BEHAVIOUR` value; falling back to the default \
                 log-and-skip behavior (expected `default` or `panic`, or unset)"
            );
            BehaviourOnError::LogAndSkip
        }
    }
}

/// A handle for controlling dialogue state.
#[derive(Debug)]
pub struct Dialogue<D, S>
where
    S: ?Sized,
{
    storage: Arc<S>,
    chat_id: ChatId,
    _phantom: PhantomData<D>,
}

// `#[derive]` requires generics to implement `Clone`, but `S` is wrapped around
// `Arc`, and `D` is wrapped around PhantomData.
impl<D, S> Clone for Dialogue<D, S>
where
    S: ?Sized,
{
    fn clone(&self) -> Self {
        Dialogue { storage: self.storage.clone(), chat_id: self.chat_id, _phantom: PhantomData }
    }
}

impl<D, S> Dialogue<D, S>
where
    D: Send + 'static,
    S: Storage<D> + ?Sized,
{
    /// Constructs a new dialogue with `storage` (where dialogues are stored)
    /// and `chat_id` of a current dialogue.
    #[must_use]
    pub fn new(storage: Arc<S>, chat_id: ChatId) -> Self {
        Self { storage, chat_id, _phantom: PhantomData }
    }

    /// Returns a chat ID associated with this dialogue.
    #[must_use]
    pub fn chat_id(&self) -> ChatId {
        self.chat_id
    }

    /// Retrieves the current state of the dialogue or `None` if there is no
    /// dialogue.
    pub async fn get(&self) -> Result<Option<D>, S::Error> {
        self.storage.clone().get_dialogue(self.chat_id).await
    }

    /// Like [`Dialogue::get`] but returns a default value if there is no
    /// dialogue.
    ///
    /// If there is no dialogue, this method stores one `D::default()` value
    /// and returns a separately constructed default after the write succeeds.
    /// A nondeterministic `Default` can therefore produce different stored
    /// and returned values. The released `D: Default` bound is preserved:
    /// [`Storage::update_dialogue`] consumes the stored value, so this method
    /// cannot generically return the persisted value without a stronger
    /// storage or type contract. The [`enter`] handler uses a private
    /// clone-aware path and the formally verified `fresh_policy` helper.
    ///
    /// A stored dialogue is returned without constructing a default.
    ///
    /// Initialization is not atomic. Concurrent calls may both observe a
    /// missing dialogue and write their own defaults; the last write wins.
    /// Each `enter` handler receives its own initialized value, which may
    /// subsequently be overwritten by a competing call. Callers that need a
    /// single initialization point must synchronize externally; atomic
    /// initialization is planned for Storage v2.
    pub async fn get_or_default(&self) -> Result<D, S::Error>
    where
        D: Default,
    {
        self.get_or_default_with_policy(|| (D::default(), || D::default())).await
    }

    // `finish_return` is called only after the single storage write succeeds.
    // Keeping it lazy preserves the public method's legacy default/write
    // ordering while allowing `enter` to return the same fresh value it stores.
    async fn get_or_default_with_policy<Prepare, Finish>(
        &self,
        prepare: Prepare,
    ) -> Result<D, S::Error>
    where
        Prepare: FnOnce() -> (D, Finish),
        Finish: FnOnce() -> D,
    {
        match self.get().await? {
            Some(existing) => Ok(existing),
            None => {
                let (to_store, finish_return) = prepare();
                self.storage.clone().update_dialogue(self.chat_id, to_store).await?;
                Ok(finish_return())
            }
        }
    }

    /// Updates the dialogue state.
    ///
    /// The dialogue type `D` must implement `From<State>` to allow implicit
    /// conversion from `State` to `D`.
    pub async fn update<State>(&self, state: State) -> Result<(), S::Error>
    where
        D: From<State>,
    {
        let new_dialogue = state.into();
        self.storage.clone().update_dialogue(self.chat_id, new_dialogue).await?;
        Ok(())
    }

    /// Updates the dialogue with a default value.
    pub async fn reset(&self) -> Result<(), S::Error>
    where
        D: Default,
    {
        self.update(D::default()).await
    }

    /// Removes the dialogue from the storage provided to [`Dialogue::new`].
    pub async fn exit(&self) -> Result<(), S::Error> {
        self.storage.clone().remove_dialogue(self.chat_id).await
    }
}

/// Errors from atomic default initialization.
#[cfg(feature = "atomic-dialogue-storage")]
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AtomicInitError<E> {
    /// A storage operation failed.
    #[error("dialogue storage error: {0}")]
    Storage(#[source] E),
    /// A competing insertion won, but the subsequent read found no state.
    #[error("dialogue disappeared during initialization")]
    ConcurrentRemoval,
}

#[cfg(feature = "atomic-dialogue-storage")]
impl<D, S> Dialogue<D, S>
where
    D: Send + 'static,
    S: AtomicStorage<D> + ?Sized,
{
    /// Inserts a state only if the dialogue is absent.
    ///
    /// See [`AtomicStorage::insert_dialogue_if_absent`] for the atomicity and
    /// cancellation contract.
    pub async fn insert_if_absent(&self, state: D) -> Result<bool, S::Error> {
        self.storage.clone().insert_dialogue_if_absent(self.chat_id, state).await
    }

    /// Returns the existing state or conditionally initializes a fresh default.
    ///
    /// A read hit never constructs a default. On a miss, the candidate is
    /// constructed once per call; competing initializers may construct
    /// different candidates, but only one can insert while the key remains
    /// present. The winner returns its candidate (a clone was passed to
    /// storage); a losing initializer reads the current state. This assumes
    /// ordinary semantic-preserving Clone and serializer behavior.
    ///
    /// A concurrent removal between a lost insertion and the read is reported
    /// as [`AtomicInitError::ConcurrentRemoval`]. No automatic retries or
    /// destructive recovery on storage errors are performed. This method does
    /// not make subsequent dialogue updates transactional.
    pub async fn get_or_default_atomic(&self) -> Result<D, AtomicInitError<S::Error>>
    where
        D: Default + Clone,
    {
        if let Some(state) = self.get().await.map_err(AtomicInitError::Storage)? {
            return Ok(state);
        }

        let candidate = D::default();
        if self.insert_if_absent(candidate.clone()).await.map_err(AtomicInitError::Storage)? {
            return Ok(candidate);
        }

        self.get()
            .await
            .map_err(AtomicInitError::Storage)?
            .ok_or(AtomicInitError::ConcurrentRemoval)
    }
}

/// Enters a dialogue context.
///
/// If [`Dialogue::get_or_default`] fails (e.g. because the storage is
/// unavailable, or the state enum was updated and the stored state can no
/// longer be decoded), the behaviour depends on the
/// `TELOXIDE_DIALOGUE_BEHAVIOUR` environmental variable:
///
/// - unset or `"panic"`: the error is logged (with its stage: read or initial
///   insert) and the update is dropped;
/// - `"default"`: a fresh default dialogue is stored and the update proceeds
///   with it. No fallback write is attempted after a read or initial-insert
///   failure (#188): an unconditional retry upsert could erase a value a
///   competing handler stored meanwhile, and a blind overwrite after a decode
///   failure could erase a concurrent repair. Failures are logged by stage
///   (without error payloads) and the update is dropped; safe conditional
///   recovery is a follow-up needing a conditional-write storage primitive;
/// - any other (invalid) value: a warning is logged and the unset behavior
///   above applies (misspellings never panic).
///
/// Note that `"panic"` is a legacy name: it currently logs and drops the update
/// instead of panicking, mirroring the behaviour when the variable is unset.
///
/// A call to this function is the same as `dptree::entry().enter_dialogue()`.
///
/// See [`HandlerExt::enter_dialogue`].
///
/// ## Dependency requirements
///
///  - `Arc<S>`
///  - `Upd`
///
/// [`HandlerExt::enter_dialogue`]: super::HandlerExt::enter_dialogue
#[must_use]
pub fn enter<Upd, S, D, Output>() -> Handler<'static, Output, DpHandlerDescription>
where
    S: Storage<D> + ?Sized + Send + Sync + 'static,
    <S as Storage<D>>::Error: Debug + Send,
    D: Default + Clone + Send + Sync + 'static,
    Upd: GetChatId + Clone + Send + Sync + 'static,
    Output: Send + Sync + 'static,
{
    dptree::filter_map(|storage: Arc<S>, upd: Upd| {
        let chat_id = upd.chat_id()?;
        Some(Dialogue::new(storage, chat_id))
    })
    .filter_map_async(|dialogue: Dialogue<D, S>| async move {
        // The env lookup is deferred to the error path (#188 review):
        // successful dispatches never read the variable.
        resolve_enter_dialogue(&dialogue, || {
            behaviour_on_error(std::env::var(TELOXIDE_DIALOGUE_BEHAVIOUR).ok().as_deref())
        })
        .await
    })
}

/// Which stage of [`resolve_enter_dialogue`] produced an error (#188).
#[derive(Clone, Copy, Debug)]
enum EnterStage {
    /// Reading the stored dialogue failed.
    Read,
    /// The row was absent and storing the fresh default failed.
    InitialInsert,
}

impl std::fmt::Display for EnterStage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EnterStage::Read => f.write_str("dialogue read"),
            EnterStage::InitialInsert => f.write_str("initial dialogue insert"),
        }
    }
}

/// Resolves the env-selected behaviour at most once, caching the outcome
/// so mutually exclusive error paths can share the single consultation.
fn resolve_behaviour<F: FnOnce() -> BehaviourOnError>(
    slot: &mut Option<F>,
    resolved: &mut Option<BehaviourOnError>,
) -> BehaviourOnError {
    *resolved.get_or_insert_with(|| slot.take().expect("behaviour closure must be available")())
}

/// Staged `enter` resolution (#188): observe, then initial insert on
/// miss, with the env-selected error behaviour applied per stage
/// instead of to the conflated `get_or_default` result.
///
/// Continuation condition is unchanged in every mode: the handler runs
/// only with a dialogue value that was observed or successfully
/// stored. Error paths never blind-write: transport/unknown read
/// errors skip without any write attempt; a *decode* failure triggers
/// exactly one conditional recovery attempt (`Storage::recover_dialogue`)
/// only in explicit `"default"` mode — in every other mode the stored
/// row is preserved untouched. A genuine miss always attempts the
/// initial insert (it is not an error path). Backends without
/// conditional support report `Unsupported` and nothing is written
/// after a read failure (on a genuine miss the legacy single upsert
/// remains, still non-atomic and not claimed otherwise). A recovery
/// error (including an ambiguous outcome) is never blindly retried.
async fn resolve_enter_dialogue<S, D>(
    dialogue: &Dialogue<D, S>,
    behaviour: impl FnOnce() -> BehaviourOnError,
) -> Option<D>
where
    S: Storage<D> + ?Sized + Send + Sync + 'static,
    <S as Storage<D>>::Error: Debug,
    D: Default + Clone + Send + 'static,
{
    use crate::dispatching::dialogue::storage::{DialogueRecovery, ObservedDialogue};

    let mut behaviour_slot = Some(behaviour);
    let mut resolved_behaviour: Option<BehaviourOnError> = None;

    // Stage 1: observe (read + version token). Transport/unknown
    // failures surface as `Err` here and never reach recovery.
    let observed = match dialogue.storage.clone().observe_dialogue(dialogue.chat_id).await {
        Ok(observed) => observed,
        Err(err) => {
            return enter_error_path(
                resolve_behaviour(&mut behaviour_slot, &mut resolved_behaviour),
                EnterStage::Read,
                &err,
            );
        }
    };

    match observed {
        ObservedDialogue::Present(existing) => Some(existing),
        ObservedDialogue::Absent(_) | ObservedDialogue::Undecodable(_) => {
            let was_absent = matches!(observed, ObservedDialogue::Absent(_));
            if !was_absent {
                // Conditional replacement of undecodable bytes runs only
                // in explicit "default" mode; other modes preserve the
                // row untouched (and `D::default()` is not constructed).
                let mode = resolve_behaviour(&mut behaviour_slot, &mut resolved_behaviour);
                if mode != BehaviourOnError::Default {
                    return enter_error_path(mode, EnterStage::Read, &"undecodable dialogue");
                }
            }
            let (to_store, to_return) = fresh_policy(D::default());
            match dialogue
                .storage
                .clone()
                .recover_dialogue(dialogue.chat_id, to_store.clone(), observed)
                .await
            {
                Ok(DialogueRecovery::Recovered(_)) => Some(to_return),
                Ok(DialogueRecovery::Existing(existing)) => Some(existing),
                Ok(DialogueRecovery::Unsupported) => {
                    if was_absent {
                        // Plain Storage on a genuine miss: the legacy
                        // single upsert (documented non-atomic).
                        match dialogue
                            .storage
                            .clone()
                            .update_dialogue(dialogue.chat_id, to_store)
                            .await
                        {
                            Ok(()) => Some(to_return),
                            Err(err) => enter_error_path(
                                resolve_behaviour(&mut behaviour_slot, &mut resolved_behaviour),
                                EnterStage::InitialInsert,
                                &err,
                            ),
                        }
                    } else {
                        // Undecodable but backend cannot conditionally
                        // replace: never blind-upsert over it. Only
                        // reachable in explicit "default" mode (gated
                        // above), where log-and-skip is the behaviour.
                        log::error!("{}", enter_failure_message(EnterStage::Read, &""));
                        None
                    }
                }
                Err(err) => {
                    // Ambiguous or transport recovery failure: no blind
                    // retry on either path.
                    let stage =
                        if was_absent { EnterStage::InitialInsert } else { EnterStage::Read };
                    enter_error_path(
                        resolve_behaviour(&mut behaviour_slot, &mut resolved_behaviour),
                        stage,
                        &err,
                    )
                }
            }
        }
    }
}

/// Formats the diagnostic for a staged `enter` failure.
///
/// The error itself is deliberately not interpolated: storage errors
/// can embed stored payloads in their `Debug`/`Display` output, and
/// diagnostics must never leak dialogue state into logs (#188). Only
/// the stage is reported; including error details here in the future
/// requires a redaction decision.
fn enter_failure_message<E: Debug>(stage: EnterStage, _error: &E) -> String {
    format!("dialogue {stage} failed; update dropped")
}

/// Applies the env-selected behaviour to a staged `enter` failure.
/// No mode writes on the error path in this slice (#188): `"default"`
/// and unset/`"panic"` both log the stage (redacted) and skip the
/// update; safe conditional recovery is a follow-up.
fn enter_error_path<D, E: Debug>(
    behaviour: BehaviourOnError,
    stage: EnterStage,
    _err: &E,
) -> Option<D> {
    match behaviour {
        BehaviourOnError::Default | BehaviourOnError::LogAndSkip => {
            log::error!("{}", enter_failure_message(stage, _err));
            None
        }
    }
}

#[cfg(test)]
mod behaviour_on_error_tests {
    use super::{behaviour_on_error, BehaviourOnError};

    /// RUN-02: the `TELOXIDE_DIALOGUE_BEHAVIOUR` truth table, pinned as a pure
    /// function so the branches are covered without mutating process state.
    #[test]
    fn pins_the_truth_table() {
        use BehaviourOnError::{Default, LogAndSkip};

        // Unset: log and skip (the historical behaviour, despite the legacy
        // `panic` name suggesting otherwise).
        assert_eq!(behaviour_on_error(None), LogAndSkip);
        // `"panic"` is a legacy alias of unset.
        assert_eq!(behaviour_on_error(Some("panic")), LogAndSkip);
        // `"default"`: store a fresh default and continue.
        assert_eq!(behaviour_on_error(Some("default")), Default);
        // Anything else -- including a misspelling, a case change and an
        // empty value -- warns and falls back to log-and-skip instead of
        // panicking.
        assert_eq!(behaviour_on_error(Some("bogus")), LogAndSkip);
        assert_eq!(behaviour_on_error(Some("DEFAULT")), LogAndSkip);
        assert_eq!(behaviour_on_error(Some("")), LogAndSkip);
    }
}

#[cfg(test)]
mod enter_stage_tests {
    use std::{
        collections::VecDeque,
        fmt,
        sync::{
            atomic::{AtomicUsize, Ordering},
            Arc, Mutex,
        },
    };

    use futures::future::BoxFuture;
    use tokio::sync::oneshot;

    use super::{
        enter_failure_message, resolve_enter_dialogue, BehaviourOnError, Dialogue, EnterStage,
    };
    use crate::{
        dispatching::dialogue::{storage::DialogueRecovery, Storage},
        types::ChatId,
    };

    #[derive(Debug)]
    enum FakeError {
        Transport,
        Decode,
    }

    impl fmt::Display for FakeError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                FakeError::Transport => f.write_str("transport failure"),
                FakeError::Decode => f.write_str("decode failure"),
            }
        }
    }

    impl std::error::Error for FakeError {}

    enum RecoverScript<D> {
        Existing(D),
        Recovered,
        Err(FakeError),
    }

    struct ReadGate {
        entered: oneshot::Sender<()>,
        release: oneshot::Receiver<()>,
    }

    struct UpdateGate {
        entered: oneshot::Sender<()>,
        release: oneshot::Receiver<()>,
        commit: bool,
        committed: Option<oneshot::Sender<()>>,
        return_release: Option<oneshot::Receiver<()>>,
    }

    /// Scripted storage tracing every stage transition of `enter`
    /// (#188): queued read/update/recover results, optional barrier
    /// gates that pause the first gated call so a competing handler can
    /// interleave deterministically (no sleeps), the currently stored
    /// value, and attempt counts. The default recover outcome is
    /// `Unsupported` (plain `Storage` semantics).
    struct FakeStorage<D> {
        stored: Mutex<Option<D>>,
        read_script: Mutex<VecDeque<Result<Option<D>, FakeError>>>,
        update_script: Mutex<VecDeque<Result<(), FakeError>>>,
        recover_script: Mutex<VecDeque<RecoverScript<D>>>,
        update_calls: AtomicUsize,
        recover_calls: AtomicUsize,
        read_gate: Mutex<Option<ReadGate>>,
        update_gate: Mutex<Option<UpdateGate>>,
    }

    impl<D> FakeStorage<D> {
        fn new(stored: Option<D>) -> Arc<Self> {
            Arc::new(Self {
                stored: Mutex::new(stored),
                read_script: Mutex::new(VecDeque::new()),
                update_script: Mutex::new(VecDeque::new()),
                recover_script: Mutex::new(VecDeque::new()),
                update_calls: AtomicUsize::new(0),
                recover_calls: AtomicUsize::new(0),
                read_gate: Mutex::new(None),
                update_gate: Mutex::new(None),
            })
        }

        fn script_read(&self, result: Result<Option<D>, FakeError>) {
            self.read_script.lock().unwrap().push_back(result);
        }

        fn script_update(&self, result: Result<(), FakeError>) {
            self.update_script.lock().unwrap().push_back(result);
        }

        fn script_recover(&self, script: RecoverScript<D>) {
            self.recover_script.lock().unwrap().push_back(script);
        }

        fn arm_read_gate(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
            let (entered_tx, entered_rx) = oneshot::channel();
            let (release_tx, release_rx) = oneshot::channel();
            *self.read_gate.lock().unwrap() =
                Some(ReadGate { entered: entered_tx, release: release_rx });
            (entered_rx, release_tx)
        }

        fn arm_update_gate(
            &self,
            commit: bool,
        ) -> (oneshot::Receiver<()>, oneshot::Sender<()>, oneshot::Receiver<()>, oneshot::Sender<()>)
        {
            let (entered_tx, entered_rx) = oneshot::channel();
            let (release_tx, release_rx) = oneshot::channel();
            let (committed_tx, committed_rx) = oneshot::channel();
            let (return_tx, return_rx) = oneshot::channel();
            *self.update_gate.lock().unwrap() = Some(UpdateGate {
                entered: entered_tx,
                release: release_rx,
                commit,
                committed: Some(committed_tx),
                return_release: Some(return_rx),
            });
            (entered_rx, release_tx, committed_rx, return_tx)
        }
    }

    impl<D: Clone> FakeStorage<D> {
        fn stored(&self) -> Option<D> {
            self.stored.lock().unwrap().clone()
        }
    }

    impl<D: Clone + Send + 'static> Storage<D> for FakeStorage<D> {
        type Error = FakeError;

        fn remove_dialogue(
            self: Arc<Self>,
            _chat_id: ChatId,
        ) -> BoxFuture<'static, Result<(), Self::Error>> {
            Box::pin(async move {
                *self.stored.lock().unwrap() = None;
                Ok(())
            })
        }

        fn update_dialogue(
            self: Arc<Self>,
            _chat_id: ChatId,
            dialogue: D,
        ) -> BoxFuture<'static, Result<(), Self::Error>> {
            Box::pin(async move {
                self.update_calls.fetch_add(1, Ordering::SeqCst);
                let gate = self.update_gate.lock().unwrap().take();
                if let Some(gate) = gate {
                    let _ = gate.entered.send(());
                    let _ = gate.release.await;
                    if gate.commit {
                        *self.stored.lock().unwrap() = Some(dialogue);
                        if let Some(committed) = gate.committed {
                            let _ = committed.send(());
                        }
                        if let Some(return_release) = gate.return_release {
                            let _ = return_release.await;
                        }
                    }
                    return Err(FakeError::Transport);
                }
                let scripted = self.update_script.lock().unwrap().pop_front();
                match scripted {
                    Some(Ok(())) | None => {
                        *self.stored.lock().unwrap() = Some(dialogue);
                        Ok(())
                    }
                    Some(Err(e)) => Err(e),
                }
            })
        }

        fn get_dialogue(
            self: Arc<Self>,
            _chat_id: ChatId,
        ) -> BoxFuture<'static, Result<Option<D>, Self::Error>> {
            Box::pin(async move {
                let gate = self.read_gate.lock().unwrap().take();
                if let Some(gate) = gate {
                    let _ = gate.entered.send(());
                    let _ = gate.release.await;
                }
                match self.read_script.lock().unwrap().pop_front() {
                    Some(scripted) => scripted,
                    None => Ok(self.stored.lock().unwrap().clone()),
                }
            })
        }

        fn is_decode_error(&self, error: &Self::Error) -> bool {
            matches!(error, FakeError::Decode)
        }

        fn recover_dialogue(
            self: Arc<Self>,
            _chat_id: ChatId,
            fresh: D,
            _observed: crate::dispatching::dialogue::storage::ObservedDialogue<D>,
        ) -> BoxFuture<'static, Result<DialogueRecovery<D>, Self::Error>>
        where
            D: Clone + Send + 'static,
        {
            Box::pin(async move {
                self.recover_calls.fetch_add(1, Ordering::SeqCst);
                match self.recover_script.lock().unwrap().pop_front() {
                    Some(RecoverScript::Existing(value)) => Ok(DialogueRecovery::Existing(value)),
                    Some(RecoverScript::Recovered) => {
                        *self.stored.lock().unwrap() = Some(fresh.clone());
                        Ok(DialogueRecovery::Recovered(fresh))
                    }
                    Some(RecoverScript::Err(e)) => Err(e),
                    None => Ok(DialogueRecovery::Unsupported),
                }
            })
        }
    }

    fn dialogue<D: Clone + Send + 'static>(
        storage: &Arc<FakeStorage<D>>,
    ) -> Dialogue<D, FakeStorage<D>> {
        Dialogue::new(Arc::clone(storage), ChatId(1))
    }

    fn default_mode() -> impl FnOnce() -> BehaviourOnError {
        || BehaviourOnError::Default
    }

    #[tokio::test]
    async fn transient_read_error_never_overwrites_valid_state() {
        let storage = FakeStorage::new(Some("valid".to_owned()));
        storage.script_read(Err(FakeError::Transport));
        let resolved = resolve_enter_dialogue(&dialogue(&storage), default_mode()).await;
        assert_eq!(resolved, None, "handler must be skipped");
        assert_eq!(storage.update_calls.load(Ordering::SeqCst), 0, "no fallback write attempted");
        assert_eq!(storage.stored().as_deref(), Some("valid"));
    }

    #[tokio::test]
    async fn decode_read_error_without_recovery_support_writes_nothing() {
        let storage = FakeStorage::new(Some("corrupt".to_owned()));
        storage.script_read(Err(FakeError::Decode));
        let resolved = resolve_enter_dialogue(&dialogue(&storage), default_mode()).await;
        assert_eq!(resolved, None);
        assert_eq!(storage.update_calls.load(Ordering::SeqCst), 0);
        assert_eq!(storage.stored().as_deref(), Some("corrupt"));
        assert_eq!(storage.recover_calls.load(Ordering::SeqCst), 1, "one conditional attempt");
    }

    #[tokio::test]
    async fn decode_read_error_recovers_via_conditional_replacement() {
        let storage = FakeStorage::new(Some("corrupt".to_owned()));
        storage.script_read(Err(FakeError::Decode));
        storage.script_recover(RecoverScript::Recovered);
        let resolved = resolve_enter_dialogue(&dialogue(&storage), default_mode()).await;
        assert_eq!(resolved.as_deref(), Some(""), "handler continues with the fresh default");
        assert_eq!(storage.stored().as_deref(), Some(""));
        assert_eq!(storage.update_calls.load(Ordering::SeqCst), 0, "recovery is not an upsert");
    }

    #[tokio::test]
    async fn decode_read_error_in_log_and_skip_mode_never_recovers() {
        // Recovery replaces stored bytes, so it is gated on explicit
        // "default" mode: in log-and-skip mode the corrupt row must be
        // preserved untouched and the handler skipped.
        let storage = FakeStorage::new(Some("corrupt".to_owned()));
        storage.script_read(Err(FakeError::Decode));
        storage.script_recover(RecoverScript::Recovered);
        let resolved =
            resolve_enter_dialogue(&dialogue(&storage), || BehaviourOnError::LogAndSkip).await;
        assert_eq!(resolved, None, "handler must be skipped");
        assert_eq!(
            storage.recover_calls.load(Ordering::SeqCst),
            0,
            "no recovery attempt outside default mode"
        );
        assert_eq!(storage.update_calls.load(Ordering::SeqCst), 0);
        assert_eq!(storage.stored().as_deref(), Some("corrupt"), "row preserved untouched");
    }

    #[tokio::test]
    async fn decode_read_error_for_invalid_env_value_skips_without_recovery() {
        // A misspelled `TELOXIDE_DIALOGUE_BEHAVIOUR` value falls back to
        // log-and-skip (via `behaviour_on_error`) instead of panicking:
        // no conditional recovery, the corrupt row is preserved, and the
        // handler is skipped.
        let storage = FakeStorage::new(Some("corrupt".to_owned()));
        storage.script_read(Err(FakeError::Decode));
        storage.script_recover(RecoverScript::Recovered);
        let resolved = resolve_enter_dialogue(&dialogue(&storage), || {
            super::behaviour_on_error(Some("bogus"))
        })
        .await;
        assert_eq!(resolved, None, "handler must be skipped");
        assert_eq!(storage.recover_calls.load(Ordering::SeqCst), 0, "no recovery attempt");
        assert_eq!(storage.update_calls.load(Ordering::SeqCst), 0);
        assert_eq!(storage.stored().as_deref(), Some("corrupt"), "row preserved untouched");
    }

    #[tokio::test]
    async fn decode_read_error_recovery_existing_returns_current_value() {
        let storage = FakeStorage::new(Some("repaired".to_owned()));
        storage.script_read(Err(FakeError::Decode));
        storage.script_recover(RecoverScript::Existing("repaired".to_owned()));
        let resolved = resolve_enter_dialogue(&dialogue(&storage), default_mode()).await;
        assert_eq!(resolved.as_deref(), Some("repaired"));
        assert_eq!(storage.update_calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn recovery_error_is_never_blindly_retried() {
        // Ambiguous outcome: recovery reports an error (its write may or
        // may not have committed). No second write may be attempted.
        let storage = FakeStorage::new(Some("corrupt".to_owned()));
        storage.script_read(Err(FakeError::Decode));
        storage.script_recover(RecoverScript::Err(FakeError::Transport));
        let resolved = resolve_enter_dialogue(&dialogue(&storage), default_mode()).await;
        assert_eq!(resolved, None);
        assert_eq!(storage.recover_calls.load(Ordering::SeqCst), 1);
        assert_eq!(storage.update_calls.load(Ordering::SeqCst), 0);
        assert_eq!(storage.stored().as_deref(), Some("corrupt"));
    }

    /// Race 1 (#188): A observes `None`, its initial write fails, B stores
    /// a valid value meanwhile — A's resolution must not retry over B.
    /// (Plain-`Storage` path: recover reports `Unsupported`, the legacy
    /// single upsert is A's gated first write.)
    #[tokio::test]
    async fn failed_initial_insert_is_not_retried_over_competitor() {
        let storage = FakeStorage::new(None::<String>);
        let (entered, release, _committed, _return) = storage.arm_update_gate(false);
        let a_storage = Arc::clone(&storage);
        let a = tokio::spawn(async move {
            resolve_enter_dialogue(&dialogue(&a_storage), default_mode()).await
        });
        entered.await.unwrap();
        storage.clone().update_dialogue(ChatId(1), "competitor".to_owned()).await.unwrap();
        release.send(()).unwrap();
        assert_eq!(a.await.unwrap(), None);
        assert_eq!(storage.stored().as_deref(), Some("competitor"));
        assert_eq!(
            storage.update_calls.load(Ordering::SeqCst),
            2,
            "A initial attempt + B write, no A retry"
        );
    }

    /// Race 1, ambiguous outcome: A's first write commits and *then*
    /// reports an error; B overwrites with a newer valid value before A
    /// resumes. A must not retry over B.
    #[tokio::test]
    async fn ambiguous_initial_insert_commit_is_not_retried_over_competitor() {
        let storage = FakeStorage::new(None::<String>);
        let (entered, release, committed, return_release) = storage.arm_update_gate(true);
        let a_storage = Arc::clone(&storage);
        let a = tokio::spawn(async move {
            resolve_enter_dialogue(&dialogue(&a_storage), default_mode()).await
        });
        entered.await.unwrap();
        release.send(()).unwrap();
        committed.await.unwrap(); // A's value is committed, error not yet returned
        storage.clone().update_dialogue(ChatId(1), "competitor".to_owned()).await.unwrap();
        return_release.send(()).unwrap();
        assert_eq!(a.await.unwrap(), None);
        assert_eq!(storage.stored().as_deref(), Some("competitor"));
        assert_eq!(storage.update_calls.load(Ordering::SeqCst), 2);
    }

    /// Race 2 (#188): A reads a decode error, B repairs the row meanwhile —
    /// A's conditional recovery observes the repair and must not
    /// overwrite it.
    #[tokio::test]
    async fn decode_error_resolution_does_not_overwrite_concurrent_repair() {
        let storage = FakeStorage::new(Some("corrupt".to_owned()));
        storage.script_read(Err(FakeError::Decode));
        storage.script_recover(RecoverScript::Existing("repaired".to_owned()));
        let (entered, release) = storage.arm_read_gate();
        let a_storage = Arc::clone(&storage);
        let a = tokio::spawn(async move {
            resolve_enter_dialogue(&dialogue(&a_storage), default_mode()).await
        });
        entered.await.unwrap();
        storage.clone().update_dialogue(ChatId(1), "repaired".to_owned()).await.unwrap();
        release.send(()).unwrap();
        assert_eq!(a.await.unwrap().as_deref(), Some("repaired"));
        assert_eq!(storage.stored().as_deref(), Some("repaired"));
        assert_eq!(storage.update_calls.load(Ordering::SeqCst), 1, "only B wrote");
    }

    #[tokio::test]
    async fn missing_row_insert_failure_is_not_retried() {
        let storage = FakeStorage::new(None::<String>);
        storage.script_update(Err(FakeError::Transport));
        let resolved = resolve_enter_dialogue(&dialogue(&storage), default_mode()).await;
        assert_eq!(resolved, None);
        assert_eq!(
            storage.update_calls.load(Ordering::SeqCst),
            1,
            "no second unconditional upsert"
        );
        assert_eq!(storage.stored(), None);
    }

    #[tokio::test]
    async fn missing_row_recovery_insert_wins_without_upsert() {
        let storage = FakeStorage::new(None::<String>);
        storage.script_recover(RecoverScript::Recovered);
        let resolved = resolve_enter_dialogue(&dialogue(&storage), default_mode()).await;
        assert_eq!(resolved.as_deref(), Some(""));
        assert_eq!(storage.stored().as_deref(), Some(""));
        assert_eq!(storage.update_calls.load(Ordering::SeqCst), 0);
        assert_eq!(storage.recover_calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn missing_row_recovery_conflict_returns_winner() {
        let storage = FakeStorage::new(Some("winner".to_owned()));
        storage.script_read(Ok(None));
        storage.script_recover(RecoverScript::Existing("winner".to_owned()));
        let resolved = resolve_enter_dialogue(&dialogue(&storage), default_mode()).await;
        assert_eq!(resolved.as_deref(), Some("winner"));
        assert_eq!(storage.update_calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn missing_row_recovery_error_is_not_blindly_retried() {
        let storage = FakeStorage::new(None::<String>);
        storage.script_recover(RecoverScript::Err(FakeError::Transport));
        let resolved = resolve_enter_dialogue(&dialogue(&storage), default_mode()).await;
        assert_eq!(resolved, None);
        assert_eq!(
            storage.update_calls.load(Ordering::SeqCst),
            0,
            "no legacy upsert after ambiguous recovery"
        );
        assert_eq!(storage.stored(), None);
    }

    #[tokio::test]
    async fn transport_read_error_log_and_skip_never_writes() {
        let storage = FakeStorage::new(Some("valid".to_owned()));
        storage.script_read(Err(FakeError::Transport));
        let resolved =
            resolve_enter_dialogue(&dialogue(&storage), || BehaviourOnError::LogAndSkip).await;
        assert_eq!(resolved, None);
        assert_eq!(storage.update_calls.load(Ordering::SeqCst), 0);
        assert_eq!(storage.recover_calls.load(Ordering::SeqCst), 0);
    }

    static DEFAULT_CALLS: AtomicUsize = AtomicUsize::new(0);

    #[derive(Clone, Debug, PartialEq)]
    struct CountingDefault(u64);

    impl Default for CountingDefault {
        fn default() -> Self {
            Self(DEFAULT_CALLS.fetch_add(1, Ordering::SeqCst) as u64 + 1)
        }
    }

    #[tokio::test]
    async fn existing_state_neither_constructs_default_nor_reads_behaviour_env() {
        let storage = FakeStorage::new(Some(CountingDefault(99)));
        let before = DEFAULT_CALLS.load(Ordering::SeqCst);
        let behaviour_calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&behaviour_calls);
        let resolved = resolve_enter_dialogue(&dialogue(&storage), move || {
            counter.fetch_add(1, Ordering::SeqCst);
            BehaviourOnError::Default
        })
        .await;
        assert_eq!(resolved, Some(CountingDefault(99)));
        assert_eq!(
            DEFAULT_CALLS.load(Ordering::SeqCst),
            before,
            "D::default() must not be constructed when state exists"
        );
        assert_eq!(
            behaviour_calls.load(Ordering::SeqCst),
            0,
            "env behaviour is consulted only on the error path"
        );
        assert_eq!(storage.update_calls.load(Ordering::SeqCst), 0);
        assert_eq!(storage.recover_calls.load(Ordering::SeqCst), 0);
    }

    #[derive(Debug)]
    struct MarkerError(String);

    impl fmt::Display for MarkerError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "{}", self.0)
        }
    }

    impl std::error::Error for MarkerError {}

    #[test]
    fn failure_messages_name_both_stages_without_error_payload() {
        let err = MarkerError("MARKER-PAYLOAD".to_owned());
        let read = enter_failure_message(EnterStage::Read, &err);
        let insert = enter_failure_message(EnterStage::InitialInsert, &err);
        assert!(read.contains("dialogue read"), "{read}");
        assert!(insert.contains("initial dialogue insert"), "{insert}");
        assert!(!read.contains("MARKER-PAYLOAD"), "{read}");
        assert!(!insert.contains("MARKER-PAYLOAD"), "{insert}");
    }
}
