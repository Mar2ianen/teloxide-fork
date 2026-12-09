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
/// - unset or `"panic"`: the error is logged and the update is dropped;
/// - `"default"`: a fresh default dialogue is stored and the update proceeds
///   with it; if storing fails as well, the failure is swallowed and the update
///   is dropped;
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
        match dialogue
            .get_or_default_with_policy(|| {
                let (to_store, to_return) = fresh_policy(D::default());
                (to_store, move || to_return)
            })
            .await
        {
            Ok(dialogue) => Some(dialogue),
            Err(err) => {
                let behaviour =
                    behaviour_on_error(std::env::var(TELOXIDE_DIALOGUE_BEHAVIOUR).ok().as_deref());
                match behaviour {
                    BehaviourOnError::Default => {
                        let (to_store, to_return) = fresh_policy(D::default());
                        dialogue.update(to_store).await.ok()?;
                        Some(to_return)
                    }
                    BehaviourOnError::LogAndSkip => {
                        log::error!("dialogue.get_or_default() failed: {err:?}");
                        None
                    }
                    BehaviourOnError::Panic => {
                        panic!(
                            "`TELOXIDE_DIALOGUE_BEHAVIOUR` env variable should be one of: \
                             default/panic"
                        )
                    }
                }
            }
        }
    })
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
