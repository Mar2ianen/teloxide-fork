//! Support for user dialogues.
//!
//! The main type is (surprise!) [`Dialogue`]. Under the hood, it is just a
//! wrapper over [`Storage`] and a chat ID. All it does is provides convenient
//! method for manipulating the dialogue state. [`Storage`] is where all
//! dialogue states are stored; it can be either [`InMemStorage`], which is a
//! simple hash map from [`std::collections`], or an advanced database wrapper
//! such as [`SqliteStorage`]. In the latter case, your dialogues are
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
//! # use teloxide::{dispatching::dialogue::InMemStorage, prelude::*};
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
//! # use teloxide::{dispatching::dialogue::InMemStorage, prelude::*};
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
    /// Unset or `"panic"` (a legacy name): log the error and drop the update.
    LogAndSkip,
    /// Any other value: panic.
    Panic,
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
        Some(_) => BehaviourOnError::Panic,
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
///   with it. The fallback write is gated (#188): after a read-stage *decode*
///   failure or an initial-insert failure it is attempted; after a read-stage
///   transport/unknown failure it is not — overwriting stored state after a
///   transient read error could destroy a valid dialogue. If the fallback write
///   itself fails, both stages are logged and the update is dropped;
/// - any other value: panics.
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
        let behaviour =
            behaviour_on_error(std::env::var(TELOXIDE_DIALOGUE_BEHAVIOUR).ok().as_deref());
        resolve_enter_dialogue(&dialogue, behaviour).await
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

/// Staged `enter` resolution (#188): read, then initial insert on miss,
/// with the env-selected error behaviour applied per stage instead of
/// to the conflated `get_or_default` result.
///
/// Continuation condition is unchanged in every mode: the handler runs
/// only with a dialogue value that was read back or successfully
/// stored. In explicit `"default"` mode a fallback write is attempted
/// only when it cannot clobber valid state blindly: after an
/// initial-insert failure (key absent) or a read-stage *decode* error
/// (`Storage::is_decode_error`). A read-stage transport/unknown error
/// skips the update (logged with its stage) — overwriting after a
/// transient read failure would destroy the stored state. Atomic
/// protection against overwriting a newer version during decode
/// recovery needs a conditional-write storage primitive (Storage v2,
/// #188 follow-up); the legacy `"default"` opt-in keeps its documented
/// upsert semantics for decode recovery until then.
async fn resolve_enter_dialogue<S, D>(
    dialogue: &Dialogue<D, S>,
    behaviour: BehaviourOnError,
) -> Option<D>
where
    S: Storage<D> + ?Sized,
    <S as Storage<D>>::Error: Debug,
    D: Default + Clone + Send + 'static,
{
    // Stage 1: read.
    let existing = match dialogue.get().await {
        Ok(existing) => existing,
        Err(err) => {
            return enter_error_path(dialogue, behaviour, EnterStage::Read, err).await;
        }
    };
    if let Some(existing) = existing {
        return Some(existing);
    }

    // Stage 2: initial insert of the fresh default.
    let (to_store, to_return) = fresh_policy(D::default());
    match dialogue.storage.clone().update_dialogue(dialogue.chat_id, to_store).await {
        Ok(()) => Some(to_return),
        Err(err) => enter_error_path(dialogue, behaviour, EnterStage::InitialInsert, err).await,
    }
}

/// Applies the env-selected behaviour to a staged `enter` failure.
/// Fallback-write failures are logged with both stages and no state
/// payload, and skip the update (#188).
async fn enter_error_path<S, D>(
    dialogue: &Dialogue<D, S>,
    behaviour: BehaviourOnError,
    stage: EnterStage,
    err: <S as Storage<D>>::Error,
) -> Option<D>
where
    S: Storage<D> + ?Sized,
    <S as Storage<D>>::Error: Debug,
    D: Default + Clone + Send + 'static,
{
    match behaviour {
        BehaviourOnError::Default => {
            let may_write = match stage {
                // Nothing valid exists to clobber: retrying the insert
                // is the legacy initialization, not an overwrite.
                EnterStage::InitialInsert => true,
                // Only decode/migration failures may overwrite; a
                // transport read error must not destroy stored state.
                EnterStage::Read => dialogue.storage.is_decode_error(&err),
            };
            if !may_write {
                log::error!(
                    "dialogue {stage} failed with a non-decode error;                      \
                     skipping fallback write: {err:?}"
                );
                return None;
            }
            let (to_store, to_return) = fresh_policy(D::default());
            match dialogue.update(to_store).await {
                Ok(()) => Some(to_return),
                Err(write_err) => {
                    log::error!(
                        "dialogue fallback write failed after {stage} error                          {err:?}: {write_err:?}"
                    );
                    None
                }
            }
        }
        BehaviourOnError::LogAndSkip => {
            log::error!("dialogue {stage} failed: {err:?}");
            None
        }
        BehaviourOnError::Panic => {
            panic!("`TELOXIDE_DIALOGUE_BEHAVIOUR` env variable should be one of: default/panic")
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
        use BehaviourOnError::{Default, LogAndSkip, Panic};

        // Unset: log and skip (the historical behaviour, despite the legacy
        // `panic` name suggesting otherwise).
        assert_eq!(behaviour_on_error(None), LogAndSkip);
        // `"panic"` is a legacy alias of unset.
        assert_eq!(behaviour_on_error(Some("panic")), LogAndSkip);
        // `"default"`: store a fresh default and continue.
        assert_eq!(behaviour_on_error(Some("default")), Default);
        // Anything else -- including a case change and an empty value --
        // panics.
        assert_eq!(behaviour_on_error(Some("bogus")), Panic);
        assert_eq!(behaviour_on_error(Some("DEFAULT")), Panic);
        assert_eq!(behaviour_on_error(Some("")), Panic);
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

    use super::{resolve_enter_dialogue, BehaviourOnError, Dialogue};
    use crate::{dispatching::dialogue::Storage, types::ChatId};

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

    /// Scripted storage tracing every stage transition of `enter` (#188):
    /// queued read/update results plus the currently stored value and
    /// the number of update attempts.
    struct FakeStorage {
        stored: Mutex<Option<String>>,
        read_script: Mutex<VecDeque<Result<Option<String>, FakeError>>>,
        update_script: Mutex<VecDeque<Result<(), FakeError>>>,
        update_calls: AtomicUsize,
    }

    impl FakeStorage {
        fn new(stored: Option<&str>) -> Arc<Self> {
            Arc::new(Self {
                stored: Mutex::new(stored.map(str::to_owned)),
                read_script: Mutex::new(VecDeque::new()),
                update_script: Mutex::new(VecDeque::new()),
                update_calls: AtomicUsize::new(0),
            })
        }

        fn script_read(&self, result: Result<Option<String>, FakeError>) {
            self.read_script.lock().unwrap().push_back(result);
        }

        fn script_update(&self, result: Result<(), FakeError>) {
            self.update_script.lock().unwrap().push_back(result);
        }

        fn stored(&self) -> Option<String> {
            self.stored.lock().unwrap().clone()
        }
    }

    impl Storage<String> for FakeStorage {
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
            dialogue: String,
        ) -> BoxFuture<'static, Result<(), Self::Error>> {
            Box::pin(async move {
                self.update_calls.fetch_add(1, Ordering::SeqCst);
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
        ) -> BoxFuture<'static, Result<Option<String>, Self::Error>> {
            Box::pin(async move {
                match self.read_script.lock().unwrap().pop_front() {
                    Some(scripted) => scripted,
                    None => Ok(self.stored.lock().unwrap().clone()),
                }
            })
        }

        fn is_decode_error(&self, error: &Self::Error) -> bool {
            matches!(error, FakeError::Decode)
        }
    }

    fn dialogue(storage: &Arc<FakeStorage>) -> Dialogue<String, FakeStorage> {
        Dialogue::new(Arc::clone(storage), ChatId(1))
    }

    /// The destructive trace from #188, now gated: valid state exists, a
    /// transient read fails, and the legacy "default" mode must NOT
    /// attempt the overwriting upsert.
    #[tokio::test]
    async fn transient_read_error_never_overwrites_valid_state() {
        let storage = FakeStorage::new(Some("valid"));
        storage.script_read(Err(FakeError::Transport));
        let resolved = resolve_enter_dialogue(&dialogue(&storage), BehaviourOnError::Default).await;
        assert_eq!(resolved, None, "handler must be skipped");
        assert_eq!(storage.update_calls.load(Ordering::SeqCst), 0, "no fallback write attempted");
        assert_eq!(storage.stored().as_deref(), Some("valid"));
    }

    #[tokio::test]
    async fn decode_read_error_fallback_writes_default_and_continues() {
        let storage = FakeStorage::new(Some("corrupt"));
        storage.script_read(Err(FakeError::Decode));
        let resolved = resolve_enter_dialogue(&dialogue(&storage), BehaviourOnError::Default).await;
        assert_eq!(resolved.as_deref(), Some(""), "handler continues with the fresh default");
        assert_eq!(storage.update_calls.load(Ordering::SeqCst), 1);
        assert_eq!(storage.stored().as_deref(), Some(""));
    }

    #[tokio::test]
    async fn decode_read_error_with_failed_fallback_write_skips_handler() {
        let storage = FakeStorage::new(Some("corrupt"));
        storage.script_read(Err(FakeError::Decode));
        storage.script_update(Err(FakeError::Transport));
        let resolved = resolve_enter_dialogue(&dialogue(&storage), BehaviourOnError::Default).await;
        assert_eq!(resolved, None, "failed fallback write must not continue the handler");
        assert_eq!(storage.update_calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            storage.stored().as_deref(),
            Some("corrupt"),
            "failed write leaves state intact"
        );
    }

    #[tokio::test]
    async fn missing_row_insert_failure_then_fallback_failure_skips() {
        let storage = FakeStorage::new(None);
        storage.script_update(Err(FakeError::Transport)); // initial insert
        storage.script_update(Err(FakeError::Transport)); // fallback write
        let resolved = resolve_enter_dialogue(&dialogue(&storage), BehaviourOnError::Default).await;
        assert_eq!(resolved, None);
        assert_eq!(storage.update_calls.load(Ordering::SeqCst), 2);
        assert_eq!(storage.stored(), None);
    }

    #[tokio::test]
    async fn missing_row_insert_failure_then_fallback_success_continues() {
        let storage = FakeStorage::new(None);
        storage.script_update(Err(FakeError::Transport)); // initial insert
        let resolved = resolve_enter_dialogue(&dialogue(&storage), BehaviourOnError::Default).await;
        assert_eq!(resolved.as_deref(), Some(""));
        assert_eq!(storage.update_calls.load(Ordering::SeqCst), 2);
        assert_eq!(storage.stored().as_deref(), Some(""));
    }

    #[tokio::test]
    async fn transport_read_error_log_and_skip_never_writes() {
        let storage = FakeStorage::new(Some("valid"));
        storage.script_read(Err(FakeError::Transport));
        let resolved =
            resolve_enter_dialogue(&dialogue(&storage), BehaviourOnError::LogAndSkip).await;
        assert_eq!(resolved, None);
        assert_eq!(storage.update_calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn existing_state_short_circuits_without_default_construction() {
        let storage = FakeStorage::new(Some("existing"));
        let resolved = resolve_enter_dialogue(&dialogue(&storage), BehaviourOnError::Default).await;
        assert_eq!(resolved.as_deref(), Some("existing"));
        assert_eq!(storage.update_calls.load(Ordering::SeqCst), 0);
    }
}
