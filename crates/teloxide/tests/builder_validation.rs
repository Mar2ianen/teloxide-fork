use std::time::Duration;

use telorite::{
    dispatching::{Dispatcher, WorkerQueueSizeError},
    dptree,
    update_listeners::{Polling, PollingConfigError},
    Bot,
};

#[test]
fn rejects_out_of_range_worker_queue_without_panicking() {
    let builder = || {
        Dispatcher::builder(
            Bot::new("123:offline"),
            dptree::endpoint(|| async { Ok::<(), ()>(()) }),
        )
    };
    let max = tokio::sync::Semaphore::MAX_PERMITS;
    assert!(matches!(builder().try_worker_queue_size(0), Err(WorkerQueueSizeError::Zero)));
    assert!(matches!(
        builder().try_worker_queue_size(max + 1),
        Err(WorkerQueueSizeError::TooLarge)
    ));
    assert!(builder().try_worker_queue_size(1).is_ok());
    assert!(builder().try_worker_queue_size(max).is_ok());
}

#[test]
fn polling_validate_and_try_build_agree_on_public_fields() {
    for limit in 0..=u8::MAX {
        let mut builder = Polling::builder(Bot::new("123:offline"));
        builder.limit = Some(limit);
        let expected = match limit {
            0 => Err(PollingConfigError::ZeroLimit),
            1..=100 => Ok(()),
            _ => Err(PollingConfigError::LimitTooLarge { limit }),
        };
        assert_eq!(builder.validate(), expected);
        assert_eq!(builder.try_build().map(drop), expected);
    }
    let mut builder = Polling::builder(Bot::new("123:offline"));
    builder.timeout = Some(Duration::new(u64::from(u32::MAX), 999_999_999));
    assert!(builder.validate().is_ok());
    let timeout = Duration::from_secs(u64::from(u32::MAX) + 1);
    builder.timeout = Some(timeout);
    let error = Err(PollingConfigError::TimeoutTooLarge { timeout });
    assert_eq!(builder.validate(), error);
    assert_eq!(builder.try_build().map(drop), error);
    assert!(Polling::builder(Bot::new("123:offline")).try_build().is_ok());
}
