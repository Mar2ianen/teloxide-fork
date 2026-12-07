//! Downstream compile fixture for `Dialogue::get_or_default`.
//!
//! This crate stands outside the workspace and consumes `teloxide` through
//! path dependencies the way an external application would. It pins the
//! breaking bound that came with the stored-default semantics of
//! `get_or_default` — `D: Default + Clone` — and is compiled and run in CI
//! against the local crates.

use std::sync::Arc;

use teloxide::{
    dispatching::dialogue::{self, InMemStorage},
    types::ChatId,
};

/// A downstream dialogue state. `Default + Clone` is the bound
/// `Dialogue::get_or_default` requires since the stored-default fix; the
/// custom `Default` makes the store/return contract observable.
#[derive(Clone, Debug, PartialEq)]
pub struct Visits {
    pub count: u32,
}

impl Default for Visits {
    fn default() -> Self {
        Self { count: 1 }
    }
}

pub type VisitsDialogue = dialogue::Dialogue<Visits, InMemStorage<Visits>>;

#[tokio::main]
async fn main() {
    // A missing dialogue is initialized from `D::default()` exactly once, and
    // the value that was stored is also the value that is returned.
    let storage: Arc<InMemStorage<Visits>> = InMemStorage::new();
    let dialogue = VisitsDialogue::new(storage, ChatId(1));
    let stored = dialogue.get_or_default().await.expect("in-memory storage cannot fail");
    assert_eq!(stored, Visits { count: 1 });

    // An existing dialogue is returned untouched: `Default` is never invoked
    // for it.
    dialogue.update(Visits { count: 7 }).await.expect("in-memory storage cannot fail");
    let existing = dialogue.get_or_default().await.expect("in-memory storage cannot fail");
    assert_eq!(existing, Visits { count: 7 });
}
