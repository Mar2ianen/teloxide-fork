//! Downstream compile fixture for `Dialogue::get_or_default`.
//!
//! This crate stands outside the workspace and consumes `teloxide` through
//! path dependencies the way an external application would. It pins the
//! breaking bound that came with the stored-default semantics of
//! `get_or_default` — `D: Default + Clone` — and is compiled and run in CI
//! against the local crates.

use std::sync::{
    atomic::{AtomicU32, Ordering},
    Arc,
};

use teloxide::{
    dispatching::dialogue::{self, InMemStorage},
    types::ChatId,
};

/// Counts `Visits::default()` calls and makes each returned value distinct.
static DEFAULT_CALLS: AtomicU32 = AtomicU32::new(0);

/// A downstream dialogue state. `Default + Clone` is the bound
/// `Dialogue::get_or_default` requires since the stored-default fix; the
/// custom `Default` makes the store/return contract observable.
#[derive(Clone, Debug, PartialEq)]
pub struct Visits {
    pub count: u32,
}

impl Default for Visits {
    fn default() -> Self {
        // A different value on every call: if `get_or_default` returned a
        // second default instead of the stored one, the equality checks below
        // would fail instead of passing accidentally.
        Self { count: DEFAULT_CALLS.fetch_add(1, Ordering::SeqCst) + 1 }
    }
}

pub type VisitsDialogue = dialogue::Dialogue<Visits, InMemStorage<Visits>>;

#[tokio::main]
async fn main() {
    // A missing dialogue is initialized from `D::default()` exactly once, and
    // the value that was stored is also the value that is returned.
    let storage: Arc<InMemStorage<Visits>> = InMemStorage::new();
    let dialogue = VisitsDialogue::new(storage, ChatId(1));
    let returned = dialogue.get_or_default().await.expect("in-memory storage cannot fail");
    assert_eq!(DEFAULT_CALLS.load(Ordering::SeqCst), 1, "exactly one default must be created");
    assert_eq!(returned, Visits { count: 1 });

    let persisted = dialogue.get().await.expect("in-memory storage cannot fail");
    assert_eq!(
        persisted,
        Some(returned),
        "the value read back from storage must equal the returned value"
    );

    // An existing dialogue is returned untouched: `Default` is never invoked
    // for it.
    dialogue.update(Visits { count: 7 }).await.expect("in-memory storage cannot fail");
    let existing = dialogue.get_or_default().await.expect("in-memory storage cannot fail");
    assert_eq!(existing, Visits { count: 7 });
    assert_eq!(
        DEFAULT_CALLS.load(Ordering::SeqCst),
        1,
        "an existing dialogue must not construct a default"
    );
}
