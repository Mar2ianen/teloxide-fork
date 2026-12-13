//! Terminal ownership for the Emscripten Dispatcher worker handle.

/// The pinned async scheduler may outlive the dispatch future. At the join
/// boundary the task has terminated; on abandonment we must hand the still
/// owned capability to the effect adapter for an abort.
pub(crate) enum WorkerEnd {
    Joined,
    Abandoned,
}

/// Empty the linear ownership slot and return the exact abort capability, if
/// an unfinished handle was abandoned. Taking the slot prevents a second
/// release (including Drop after a finished poll) from reusing that handle.
pub(crate) fn release_worker<T>(slot: &mut Option<T>, end: WorkerEnd) -> Option<T> {
    let owned = slot.take();
    match end {
        WorkerEnd::Joined => None,
        WorkerEnd::Abandoned => owned,
    }
}

#[cfg(test)]
mod tests {
    use super::{release_worker, WorkerEnd};

    #[test]
    fn exact_capability_consumed_without_replay_only_on_abandonment() {
        // Deliberately non-Copy/Clone: the production API hands back
        // the original owned capability, not a copy or surrogate.
        struct Handle(u64);
        for id in [0, 37, u64::MAX] {
            for joined in [false, true] {
                let mut slot = Some(Handle(id));
                let action = release_worker(
                    &mut slot,
                    if joined {
                        WorkerEnd::Joined
                    } else {
                        WorkerEnd::Abandoned
                    },
                );
                assert!(slot.is_none());
                assert_eq!(
                    action.map(|handle| handle.0),
                    if joined { None } else { Some(id) }
                );
                assert!(release_worker(&mut slot, WorkerEnd::Abandoned).is_none());
                assert!(release_worker(&mut slot, WorkerEnd::Joined).is_none());
            }
        }
        let mut empty: Option<Handle> = None;
        assert!(release_worker(&mut empty, WorkerEnd::Abandoned).is_none());
        assert!(release_worker(&mut empty, WorkerEnd::Joined).is_none());
    }
}
