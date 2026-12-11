//! Shared bounded reference-model contract for dialogue storages (#378).
//!
//! A deterministic LCG drives a fixed operation sequence over a small
//! key space; after every operation the storage must agree with an
//! independent `HashMap` model for every key. The same sequences run
//! against every backend (InMem/SQLite locally, PostgreSQL/Redis under
//! their CI gates), so a divergence in any backend fails identically.
//! Bounds: 4 keys, 5 values (including the empty string, whose
//! `Some("")` vs `None` distinction matters), ~300 operations per run.
//! These are sampled histories, not exhaustive enumeration, even in this
//! domain.

#![allow(dead_code)]

use std::{collections::HashMap, fmt::Debug, sync::Arc};

#[cfg(feature = "atomic-dialogue-storage")]
use teloxide::dispatching::dialogue::AtomicStorage;
use teloxide::{dispatching::dialogue::Storage, types::ChatId};

const KEYS: [ChatId; 4] = [ChatId(1), ChatId(11), ChatId(256), ChatId(999)];
const VALUES: [&str; 5] = ["", "a", "bb", "ccc", "dddd"];

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

async fn assert_matches_model<S>(storage: &Arc<S>, model: &HashMap<ChatId, String>)
where
    S: Storage<String> + Send + Sync + 'static,
    S::Error: Debug,
{
    for key in KEYS {
        assert_eq!(
            storage.clone().get_dialogue(key).await.unwrap(),
            model.get(&key).cloned(),
            "model divergence at {key:?}"
        );
    }
}

/// Removes every model key, restoring the empty state the shared
/// CI databases are assumed to start from.
pub async fn cleanup_keys<S>(storage: &Arc<S>)
where
    S: Storage<String> + Send + Sync + 'static,
    S::Error: Debug,
{
    for key in KEYS {
        let _ = storage.clone().remove_dialogue(key).await;
    }
}

/// Bounded deterministic sequence of update/remove/get over the key
/// space, checked against the reference model after every operation.
/// Removing an absent key must error (backend-specific error type;
/// only `is_err` is asserted here) and must not change state.
pub async fn run_reference_model<S>(storage: Arc<S>, seed: u64, ops: usize)
where
    S: Storage<String> + Send + Sync + 'static,
    S::Error: Debug,
{
    let mut model: HashMap<ChatId, String> = HashMap::new();
    assert_matches_model(&storage, &model).await;
    let mut rng = Lcg(seed);
    for _ in 0..ops {
        let r = rng.next();
        let key = KEYS[(r as usize) % KEYS.len()];
        match r % 10 {
            0..=4 => {
                let value = VALUES[(rng.next() as usize) % VALUES.len()].to_owned();
                storage.clone().update_dialogue(key, value.clone()).await.unwrap();
                model.insert(key, value);
            }
            5..=6 => {
                let result = storage.clone().remove_dialogue(key).await;
                if model.remove(&key).is_some() {
                    result.unwrap();
                } else {
                    assert!(result.is_err(), "removing absent {key:?} must error");
                }
            }
            _ => {} // get-only step: state must be unchanged
        }
        assert_matches_model(&storage, &model).await;
    }
}

/// Same bounded model including `insert_if_absent` transitions: the
/// model insert succeeds iff the key is absent, and a rejected insert
/// leaves the stored value untouched (rejected-transition atomicity).
#[cfg(feature = "atomic-dialogue-storage")]
pub async fn run_atomic_reference_model<S>(storage: Arc<S>, seed: u64, ops: usize)
where
    S: AtomicStorage<String> + Storage<String> + Send + Sync + 'static,
    S::Error: Debug,
{
    let mut model: HashMap<ChatId, String> = HashMap::new();
    assert_matches_model(&storage, &model).await;
    let mut rng = Lcg(seed);
    for _ in 0..ops {
        let r = rng.next();
        let key = KEYS[(r as usize) % KEYS.len()];
        match r % 10 {
            0..=3 => {
                let value = VALUES[(rng.next() as usize) % VALUES.len()].to_owned();
                let inserted =
                    storage.clone().insert_dialogue_if_absent(key, value.clone()).await.unwrap();
                let expected = !model.contains_key(&key);
                assert_eq!(inserted, expected, "insert_if_absent({key:?})");
                if expected {
                    model.insert(key, value);
                }
            }
            4..=6 => {
                let value = VALUES[(rng.next() as usize) % VALUES.len()].to_owned();
                storage.clone().update_dialogue(key, value.clone()).await.unwrap();
                model.insert(key, value);
            }
            7..=8 => {
                let result = storage.clone().remove_dialogue(key).await;
                if model.remove(&key).is_some() {
                    result.unwrap();
                } else {
                    assert!(result.is_err(), "removing absent {key:?} must error");
                }
            }
            _ => {}
        }
        assert_matches_model(&storage, &model).await;
    }
}

/// Eight concurrent initializers race one key: exactly one
/// `insert_if_absent` wins, and the stored value is the winner's.
#[cfg(feature = "atomic-dialogue-storage")]
pub async fn run_concurrent_insert_race<S>(storage: Arc<S>, chat: ChatId)
where
    S: AtomicStorage<String> + Storage<String> + Send + Sync + 'static,
    S::Error: Debug,
{
    let barrier = Arc::new(tokio::sync::Barrier::new(8));
    let mut tasks = Vec::new();
    for i in 0..8_u32 {
        let storage = Arc::clone(&storage);
        let barrier = Arc::clone(&barrier);
        tasks.push(tokio::spawn(async move {
            barrier.wait().await;
            let value = format!("racer-{i}");
            let inserted =
                storage.clone().insert_dialogue_if_absent(chat, value.clone()).await.unwrap();
            (inserted, value)
        }));
    }
    let mut winners = Vec::new();
    for task in tasks {
        let (inserted, value) = task.await.unwrap();
        if inserted {
            winners.push(value);
        }
    }
    assert_eq!(winners.len(), 1, "exactly one concurrent initializer may win");
    assert_eq!(
        storage.clone().get_dialogue(chat).await.unwrap().as_deref(),
        Some(winners[0].as_str())
    );
}
